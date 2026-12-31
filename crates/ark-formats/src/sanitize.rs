use ark_types::PackageId;

use crate::model::{ExtractedLink, LinkKind, OutlineHeading};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedHtml {
    pub safe_html: String,
    pub outline: Vec<OutlineHeading>,
    pub links: Vec<ExtractedLink>,
}

const FORBIDDEN_SUBTREE_TAGS: &[&str] = &[
    "script", "iframe", "frame", "frameset", "object", "embed", "applet",
];

const FORBIDDEN_VOID_OR_WRAPPER_TAGS: &[&str] = &[
    "base", "meta", "form", "input", "button", "textarea", "select",
];

/// Resolves a relative link/asset target against the directory of `current_entry_path`
/// without allowing traversal above the virtual package root.
pub fn resolve_relative_virtual_path(current_entry_path: &str, raw_target: &str) -> Option<String> {
    let target_no_frag = raw_target.split('#').next().unwrap_or("").trim();
    let target_clean = target_no_frag.split('?').next().unwrap_or("").trim();
    if target_clean.is_empty() || target_clean.contains('\\') || target_clean.contains('\0') {
        return None;
    }

    let mut stack: Vec<&str> = Vec::new();
    if !target_clean.starts_with('/')
        && let Some((parent, _)) = current_entry_path.rsplit_once('/')
    {
        for seg in parent.split('/') {
            if !seg.is_empty() && seg != "." {
                stack.push(seg);
            }
        }
    }

    for seg in target_clean.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                stack.pop();
            }
            other => stack.push(other),
        }
    }

    if stack.is_empty() {
        None
    } else {
        Some(stack.join("/"))
    }
}

fn is_dangerous_uri(val: &str) -> bool {
    let cleaned: String = val
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect::<String>()
        .to_ascii_lowercase();
    cleaned.starts_with("javascript:")
        || cleaned.starts_with("vbscript:")
        || cleaned.starts_with("data:text/html")
        || cleaned.starts_with("data:application/xhtml")
}

fn is_external_uri(val: &str) -> bool {
    let lower = val.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

fn escape_attr(val: &str) -> String {
    let mut out = String::with_capacity(val.len());
    for ch in val.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

#[derive(Debug)]
struct ParsedAttr {
    name_lower: String,
    value: Option<String>,
}

fn parse_tag(inner: &str) -> Option<(bool, bool, String, Vec<ParsedAttr>)> {
    let trimmed = inner.trim();
    if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
        return None;
    }
    let is_closing = trimmed.starts_with('/');
    let rest = if is_closing {
        trimmed[1..].trim_start()
    } else {
        trimmed
    };
    let is_self_closing = !is_closing && rest.ends_with('/');
    let body = if is_self_closing {
        rest[..rest.len() - 1].trim_end()
    } else {
        rest
    };

    let mut chars = body.char_indices().peekable();
    let mut name_end = body.len();
    for (idx, ch) in chars.by_ref() {
        if ch.is_whitespace() || ch == '/' {
            name_end = idx;
            break;
        }
    }
    let tag_name = body[..name_end].to_ascii_lowercase();
    if tag_name.is_empty() {
        return None;
    }
    if is_closing {
        return Some((true, false, tag_name, Vec::new()));
    }

    let attr_str = body[name_end..].trim();
    let mut attrs = Vec::new();
    let bytes = attr_str.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' {
            i += 1;
        }
        let raw_name = &attr_str[name_start..i];
        if raw_name.is_empty() {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let quote = bytes[i];
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != quote {
                    i += 1;
                }
                let val = attr_str[val_start..i].to_owned();
                if i < bytes.len() {
                    i += 1;
                }
                Some(val)
            } else {
                let val_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                Some(attr_str[val_start..i].to_owned())
            }
        } else {
            None
        };

        attrs.push(ParsedAttr {
            name_lower: raw_name.to_ascii_lowercase(),
            value,
        });
    }

    Some((false, is_self_closing, tag_name, attrs))
}

fn heading_level(tag: &str) -> Option<u8> {
    match tag {
        "h1" => Some(1),
        "h2" => Some(2),
        "h3" => Some(3),
        "h4" => Some(4),
        "h5" => Some(5),
        "h6" => Some(6),
        _ => None,
    }
}

/// Sanitizes untrusted document HTML in-memory, strips scripts/event-handlers, extracts headings
/// and links, and rewrites relative media `src` URLs to stream via ARK's zero-copy `ark://` protocol.
pub fn sanitize_and_rewrite_html(
    raw_html: &str,
    package_id: &PackageId,
    current_entry_path: &str,
) -> SanitizedHtml {
    let pkg_slug = package_id
        .as_str()
        .strip_prefix("ark:pkg:")
        .unwrap_or(package_id.as_str());

    let mut out = String::with_capacity(raw_html.len());
    let mut outline = Vec::new();
    let mut links = Vec::new();

    let mut suppressed_tag: Option<String> = None;
    let mut active_heading: Option<(u8, String, String)> = None;
    let mut active_link: Option<(String, LinkKind, String)> = None;
    let mut heading_counter = 0usize;

    let mut cursor = 0usize;
    while cursor < raw_html.len() {
        let rest = &raw_html[cursor..];
        let Some(lt_rel) = rest.find('<') else {
            if suppressed_tag.is_none() {
                out.push_str(rest);
                if let Some((_, _, ref mut h_text)) = active_heading {
                    h_text.push_str(rest);
                }
                if let Some((_, _, ref mut l_text)) = active_link {
                    l_text.push_str(rest);
                }
            }
            break;
        };

        let text_before = &rest[..lt_rel];
        if suppressed_tag.is_none() && !text_before.is_empty() {
            out.push_str(text_before);
            if let Some((_, _, ref mut h_text)) = active_heading {
                h_text.push_str(text_before);
            }
            if let Some((_, _, ref mut l_text)) = active_link {
                l_text.push_str(text_before);
            }
        }

        let after_lt = &rest[lt_rel + 1..];
        if after_lt.starts_with("!--") {
            if let Some(end_comment) = after_lt.find("-->") {
                cursor += lt_rel + 1 + end_comment + 3;
                continue;
            } else {
                break;
            }
        }

        let Some(gt_rel) = after_lt.find('>') else {
            break;
        };
        let tag_inner = &after_lt[..gt_rel];
        cursor += lt_rel + 1 + gt_rel + 1;

        let Some((is_closing, is_self_closing, tag_name, attrs)) = parse_tag(tag_inner) else {
            continue;
        };

        if let Some(ref sup) = suppressed_tag {
            if is_closing && &tag_name == sup {
                suppressed_tag = None;
            }
            continue;
        }

        if FORBIDDEN_SUBTREE_TAGS.contains(&tag_name.as_str()) {
            if !is_closing && !is_self_closing {
                suppressed_tag = Some(tag_name);
            }
            continue;
        }

        if FORBIDDEN_VOID_OR_WRAPPER_TAGS.contains(&tag_name.as_str()) {
            continue;
        }

        // Extract body inner fragments if full HTML document is wrapped in <html>/<head>/<body>
        if tag_name == "head" {
            if !is_closing && !is_self_closing {
                suppressed_tag = Some("head".to_owned());
            }
            continue;
        }
        if matches!(tag_name.as_str(), "html" | "body") {
            continue;
        }

        if is_closing {
            if heading_level(&tag_name).is_some()
                && let Some((lvl, anchor, text)) = active_heading.take()
            {
                let clean = text.split_whitespace().collect::<Vec<_>>().join(" ");
                if !clean.is_empty() {
                    outline.push(OutlineHeading {
                        level: lvl,
                        text: clean,
                        anchor,
                    });
                }
            }
            if tag_name == "a"
                && let Some((target, kind, label)) = active_link.take()
            {
                let clean_label = label.split_whitespace().collect::<Vec<_>>().join(" ");
                links.push(ExtractedLink {
                    target,
                    label: clean_label,
                    kind,
                });
            }
            out.push_str("</");
            out.push_str(&tag_name);
            out.push('>');
            continue;
        }

        let mut clean_attrs: Vec<(String, Option<String>)> = Vec::new();
        let mut existing_id: Option<String> = None;

        for attr in attrs {
            if attr.name_lower.starts_with("on")
                || matches!(
                    attr.name_lower.as_str(),
                    "srcdoc" | "formaction" | "xlink:href"
                )
            {
                continue;
            }
            if let Some(ref val) = attr.value
                && matches!(
                    attr.name_lower.as_str(),
                    "href" | "src" | "action" | "poster"
                )
                && is_dangerous_uri(val)
            {
                continue;
            }

            if attr.name_lower == "id"
                && let Some(ref id_val) = attr.value
            {
                existing_id = Some(id_val.clone());
            }

            if attr.name_lower == "src"
                && matches!(tag_name.as_str(), "img" | "audio" | "video" | "source")
                && let Some(ref val) = attr.value
            {
                let trimmed = val.trim();
                if !is_external_uri(trimmed)
                    && !trimmed.starts_with("data:image/")
                    && let Some(resolved) =
                        resolve_relative_virtual_path(current_entry_path, trimmed)
                {
                    let ark_url = format!("http://ark.localhost/pkg/{pkg_slug}/asset/{resolved}");
                    clean_attrs.push(("src".to_owned(), Some(ark_url)));
                    continue;
                }
            }

            if attr.name_lower == "href"
                && tag_name == "a"
                && let Some(ref val) = attr.value
            {
                let trimmed = val.trim();
                if let Some(concept) = trimmed.strip_prefix("ark-wiki:") {
                    clean_attrs.push(("href".to_owned(), Some(format!("#wiki:{concept}"))));
                    clean_attrs.push(("data-ark-wiki".to_owned(), Some(concept.to_owned())));
                    active_link = Some((concept.to_owned(), LinkKind::WikiConcept, String::new()));
                    continue;
                } else if is_external_uri(trimmed) {
                    clean_attrs.push(("href".to_owned(), Some(trimmed.to_owned())));
                    clean_attrs.push(("rel".to_owned(), Some("noopener noreferrer".to_owned())));
                    active_link = Some((trimmed.to_owned(), LinkKind::ExternalUrl, String::new()));
                    continue;
                } else if !trimmed.starts_with('#')
                    && let Some(resolved) =
                        resolve_relative_virtual_path(current_entry_path, trimmed)
                {
                    clean_attrs.push(("href".to_owned(), Some(format!("#entry:{resolved}"))));
                    clean_attrs.push(("data-ark-entry".to_owned(), Some(resolved.clone())));
                    active_link = Some((resolved, LinkKind::InternalEntry, String::new()));
                    continue;
                }
            }

            clean_attrs.push((attr.name_lower, attr.value));
        }

        if let Some(lvl) = heading_level(&tag_name) {
            heading_counter += 1;
            let anchor = existing_id.unwrap_or_else(|| {
                let generated = format!("ark-h-{heading_counter}");
                clean_attrs.push(("id".to_owned(), Some(generated.clone())));
                generated
            });
            active_heading = Some((lvl, anchor, String::new()));
        }

        out.push('<');
        out.push_str(&tag_name);
        for (name, val) in clean_attrs {
            out.push(' ');
            out.push_str(&name);
            if let Some(v) = val {
                out.push_str("=\"");
                out.push_str(&escape_attr(&v));
                out.push('"');
            }
        }
        if is_self_closing {
            out.push_str(" />");
        } else {
            out.push('>');
        }
    }

    SanitizedHtml {
        safe_html: out,
        outline,
        links,
    }
}

/// Fast single-pass HTML-to-text & heading extractor dedicated to full-text indexing.
/// Skips `<script>`, `<style>`, `<noscript>`, and `<svg>` subtrees completely and avoids
/// attribute parsing, link rewriting, and HTML output serialization.
pub fn extract_indexable_text_and_headings(raw_html: &str) -> (String, Vec<OutlineHeading>) {
    let mut plain = String::with_capacity(raw_html.len() / 2);
    let mut outline = Vec::new();
    let mut skip_tag: Option<&'static str> = None;
    let mut active_heading: Option<(u8, String)> = None;
    let mut prev_space = true;

    let bytes = raw_html.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;

    let push_char = |buf: &mut String, prev_ws: &mut bool, ch: char| {
        if ch.is_whitespace() {
            if !*prev_ws {
                buf.push(' ');
                *prev_ws = true;
            }
        } else {
            buf.push(ch);
            *prev_ws = false;
        }
    };

    let push_str_collapsed = |buf: &mut String, prev_ws: &mut bool, s: &str| {
        for ch in s.chars() {
            push_char(buf, prev_ws, ch);
        }
    };

    while pos < len {
        if bytes[pos] == b'<'
            && let Some(rel_end) = raw_html[pos..].find('>')
        {
            let inner = raw_html[pos + 1..pos + rel_end].trim();
            pos += rel_end + 1;

            if inner.is_empty() || inner.starts_with('!') || inner.starts_with('?') {
                continue;
            }

            let is_closing = inner.starts_with('/');
            let rest = if is_closing {
                inner[1..].trim_start()
            } else {
                inner
            };
            let name_end = rest
                .find(|c: char| c.is_whitespace() || c == '/')
                .unwrap_or(rest.len());
            let tag = rest[..name_end].to_ascii_lowercase();

            if let Some(skipping) = skip_tag {
                if is_closing && tag == skipping {
                    skip_tag = None;
                }
                continue;
            }

            if !is_closing {
                match tag.as_str() {
                    "script" => {
                        skip_tag = Some("script");
                        continue;
                    }
                    "style" => {
                        skip_tag = Some("style");
                        continue;
                    }
                    "noscript" => {
                        skip_tag = Some("noscript");
                        continue;
                    }
                    "svg" => {
                        skip_tag = Some("svg");
                        continue;
                    }
                    "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                        if let Ok(lvl) = tag[1..].parse::<u8>() {
                            active_heading = Some((lvl, String::new()));
                        }
                    }
                    _ => {}
                }
            } else if matches!(tag.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
                && let Some((level, h_text)) = active_heading.take()
            {
                let trimmed = h_text.trim().to_owned();
                if !trimmed.is_empty() {
                    let anchor: String = trimmed
                        .to_lowercase()
                        .chars()
                        .map(|c| if c.is_alphanumeric() { c } else { '-' })
                        .collect();
                    outline.push(OutlineHeading {
                        level,
                        text: trimmed,
                        anchor: anchor.trim_matches('-').to_owned(),
                    });
                }
            }

            if !prev_space {
                plain.push(' ');
                prev_space = true;
            }
            continue;
        }

        let next_lt = raw_html[pos..].find('<').map_or(len, |r| pos + r);
        let text_chunk = &raw_html[pos..next_lt];
        pos = next_lt;

        if skip_tag.is_some() {
            continue;
        }

        let mut ti = 0usize;
        let tbytes = text_chunk.as_bytes();
        while ti < tbytes.len() {
            if tbytes[ti] == b'&'
                && let Some(semi_rel) = text_chunk[ti..].find(';').filter(|&s| s <= 10)
            {
                let entity = &text_chunk[ti..ti + semi_rel + 1];
                let decoded = match entity {
                    "&amp;" => Some("&"),
                    "&lt;" => Some("<"),
                    "&gt;" => Some(">"),
                    "&quot;" => Some("\""),
                    "&#39;" | "&apos;" => Some("'"),
                    "&nbsp;" => Some(" "),
                    _ => None,
                };
                if let Some(d) = decoded {
                    push_str_collapsed(&mut plain, &mut prev_space, d);
                    if let Some((_, ref mut hb)) = active_heading {
                        hb.push_str(d);
                    }
                    ti += semi_rel + 1;
                    continue;
                }
            }
            let ch = text_chunk[ti..].chars().next().unwrap_or(' ');
            push_char(&mut plain, &mut prev_space, ch);
            if let Some((_, ref mut hb)) = active_heading {
                if ch.is_whitespace() {
                    if !hb.ends_with(' ') {
                        hb.push(' ');
                    }
                } else {
                    hb.push(ch);
                }
            }
            ti += ch.len_utf8();
        }
    }

    (plain.trim().to_owned(), outline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_scripts_event_handlers_and_rewrites_assets() {
        let pkg = PackageId::parse("wikipedia.en").expect("valid pkg");
        let raw = r#"<html><head><title>Ignored</title><script>alert(1)</script></head>
        <body>
            <h1 onclick="evil()">Water Filtration</h1>
            <p>Read <a href="javascript:alert(2)">bad</a> or <a href="../Boiling">Boiling</a>.</p>
            <img src="../I/filter.png" onerror="steal()" alt="diagram" />
            <iframe src="https://evil.example">inside</iframe>
        </body></html>"#;

        let res = sanitize_and_rewrite_html(raw, &pkg, "A/Water_Filtration");
        assert!(!res.safe_html.contains("<script"));
        assert!(!res.safe_html.contains("alert("));
        assert!(!res.safe_html.contains("onclick"));
        assert!(!res.safe_html.contains("onerror"));
        assert!(!res.safe_html.contains("<iframe"));
        assert!(
            res.safe_html
                .contains("http://ark.localhost/pkg/wikipedia.en/asset/I/filter.png")
        );
        assert!(res.safe_html.contains("data-ark-entry=\"Boiling\""));
        assert_eq!(res.outline.len(), 1);
        assert_eq!(res.outline[0].text, "Water Filtration");
        assert_eq!(res.links.len(), 1);
        assert_eq!(res.links[0].target, "Boiling");
    }

    #[test]
    fn extracts_indexable_plain_text_and_headings_fast() {
        let raw = r#"<html><head><style>.x{color:red}</style><script>evil()</script></head>
        <body><h1>Water &amp; Ice</h1><p>Pure   H2O&nbsp;freezes.</p>
        <h2>Boiling</h2><svg><text>ignored</text></svg><p>At 100C.</p></body></html>"#;

        let (plain, outline) = extract_indexable_text_and_headings(raw);
        assert!(!plain.contains("evil()"));
        assert!(!plain.contains("color:red"));
        assert!(!plain.contains("ignored"));
        assert!(plain.contains("Water & Ice"));
        assert!(plain.contains("Pure H2O freezes."));
        assert!(plain.contains("At 100C."));
        assert_eq!(outline.len(), 2);
        assert_eq!(outline[0].level, 1);
        assert_eq!(outline[0].text, "Water & Ice");
        assert_eq!(outline[1].level, 2);
        assert_eq!(outline[1].text, "Boiling");
    }
}
