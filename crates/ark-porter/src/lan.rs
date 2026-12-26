use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ark_types::ArkError;
use ark_vfs::VirtualPath;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::bundle::{
    BundleImportReport, BundledFileEntry, PORTER_BUNDLE_VERSION, PORTER_MANIFEST_FILE,
    PortableBundleManifest, hash_file_sha256, read_bundle_manifest, sanitize_slug,
};

static TOKEN_NONCE: AtomicU64 = AtomicU64::new(1);
const LAN_CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalTransferSessionInfo {
    pub bind_addr: String,
    pub lan_ip: String,
    pub port: u16,
    pub pairing_token: String,
    pub pairing_url: String,
    pub manifest_url: String,
    pub profile_name: String,
    pub total_bundle_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalTransferStats {
    pub running: bool,
    pub bytes_served: u64,
    pub requests_served: u64,
    pub rejected_unauthorized: u64,
}

#[derive(Debug)]
struct SharedServerState {
    stop_flag: AtomicBool,
    bytes_served: AtomicU64,
    requests_served: AtomicU64,
    rejected_unauthorized: AtomicU64,
    bundle_dir: PathBuf,
    manifest: PortableBundleManifest,
    allowed_paths: HashSet<String>,
    token: String,
}

/// Handle to a running zero-internet LAN Wi-Fi transfer server.
#[derive(Debug)]
pub struct LocalTransferServer {
    info: LocalTransferSessionInfo,
    shared: Arc<SharedServerState>,
    accept_thread: Option<JoinHandle<()>>,
}

impl LocalTransferServer {
    /// Starts a token-protected HTTP server serving an exported Porter bundle over LAN/Hotspot.
    pub fn start(
        bundle_dir: impl AsRef<Path>,
        bind_addr: &str,
        custom_token: Option<String>,
    ) -> Result<Self, ArkError> {
        let root = bundle_dir.as_ref().to_path_buf();
        let manifest = read_bundle_manifest(&root)?;
        let allowed_paths: HashSet<String> = manifest
            .all_files()
            .into_iter()
            .map(|e| e.rel_path.clone())
            .collect();

        let listener = TcpListener::bind(bind_addr)?;
        let local_addr = listener.local_addr()?;
        let port = local_addr.port();

        let lan_ip = if local_addr.ip().is_loopback() {
            "127.0.0.1".to_owned()
        } else {
            detect_primary_lan_ipv4().unwrap_or_else(|| "127.0.0.1".to_owned())
        };

        let token = custom_token.unwrap_or_else(generate_one_time_token);
        let pairing_url = format!("http://{lan_ip}:{port}/pair/{token}");
        let manifest_url = format!("{pairing_url}/manifest.json");

        let info = LocalTransferSessionInfo {
            bind_addr: local_addr.to_string(),
            lan_ip,
            port,
            pairing_token: token.clone(),
            pairing_url,
            manifest_url,
            profile_name: manifest.profile_name.clone(),
            total_bundle_bytes: manifest.total_bundle_bytes,
        };

        let shared = Arc::new(SharedServerState {
            stop_flag: AtomicBool::new(false),
            bytes_served: AtomicU64::new(0),
            requests_served: AtomicU64::new(0),
            rejected_unauthorized: AtomicU64::new(0),
            bundle_dir: root,
            manifest,
            allowed_paths,
            token,
        });

        let loop_state = Arc::clone(&shared);
        let accept_thread = thread::spawn(move || {
            for incoming in listener.incoming() {
                if loop_state.stop_flag.load(Ordering::Acquire) {
                    break;
                }
                if let Ok(stream) = incoming {
                    if loop_state.stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    let conn_state = Arc::clone(&loop_state);
                    thread::spawn(move || {
                        let _ = handle_lan_connection(stream, &conn_state);
                    });
                }
            }
        });

        Ok(Self {
            info,
            shared,
            accept_thread: Some(accept_thread),
        })
    }

    pub fn info(&self) -> &LocalTransferSessionInfo {
        &self.info
    }

    pub fn stats(&self) -> LocalTransferStats {
        LocalTransferStats {
            running: !self.shared.stop_flag.load(Ordering::Acquire),
            bytes_served: self.shared.bytes_served.load(Ordering::Relaxed),
            requests_served: self.shared.requests_served.load(Ordering::Relaxed),
            rejected_unauthorized: self.shared.rejected_unauthorized.load(Ordering::Relaxed),
        }
    }

    pub fn stop(&mut self) {
        if !self.shared.stop_flag.swap(true, Ordering::AcqRel) {
            let wake_addr = format!("127.0.0.1:{}", self.info.port);
            let _ = TcpStream::connect_timeout(
                &wake_addr.parse().unwrap_or_else(|_| {
                    std::net::SocketAddr::from(([127, 0, 0, 1], self.info.port))
                }),
                Duration::from_millis(100),
            );
        }
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for LocalTransferServer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Detects the host's primary outbound LAN IPv4 address offline (no packets transmitted).
pub fn detect_primary_lan_ipv4() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("192.0.2.1:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip.to_string())
    }
}

fn generate_one_time_token() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seq = TOKEN_NONCE.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(seq.to_le_bytes());
    hasher.update(pid.to_le_bytes());
    let digest = hex::encode(hasher.finalize());
    digest[..24].to_owned()
}

fn write_simple_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(hdr.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn render_mobile_portal_html(state: &SharedServerState) -> String {
    let prefix = format!("/pair/{}", state.token);
    let app_card = if let Some(app) = &state.manifest.app_installer {
        format!(
            r#"<div class="card"><h2>Step 1 &middot; Install ARK App</h2><p>Includes <code>{}</code> ({:.1} MB)</p><a class="btn" href="{prefix}/file/{}">Download ARK Installer</a></div>"#,
            app.rel_path,
            app.size_bytes as f64 / (1024.0 * 1024.0),
            app.rel_path,
            prefix = prefix
        )
    } else {
        String::new()
    };

    let mut items_html = String::new();
    for pkg in &state.manifest.packages {
        items_html.push_str(&format!(
            "<li><b>{}</b> ({}) &mdash; <a href=\"{prefix}/file/{}\">download archive</a></li>",
            pkg.name,
            pkg.version,
            pkg.archive_file.rel_path,
            prefix = prefix
        ));
    }

    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>ARK Porter &middot; {profile}</title>
<style>
  body {{ margin:0; padding:24px 16px; background:#EFEBD8; color:#2A2428; font:15px/1.5 system-ui,sans-serif; }}
  main {{ max-width:560px; margin:0 auto; }}
  .card {{ background:#FAF8F0; border:1px solid #D8D1B8; border-radius:14px; padding:16px 18px; margin-top:14px; }}
  .btn {{ display:inline-block; margin-top:8px; background:#2A2428; color:#EFEBD8; text-decoration:none; padding:10px 16px; border-radius:10px; font-weight:600; }}
  code {{ background:#E7E2CA; padding:2px 6px; border-radius:6px; word-break:break-all; }}
</style>
</head>
<body>
<main>
  <h1>ARK Porter Wi-Fi Transfer</h1>
  <p>Profile: <b>{profile}</b> &middot; Total: <b>{mb:.2} MB</b></p>
  {app_card}
  <div class="card">
    <h2>Pull Bundle into ARK</h2>
    <p>Paste this pairing link inside ARK Porter on your target device:</p>
    <p><code>{prefix}/manifest.json</code></p>
    <ul>{items_html}</ul>
  </div>
</main>
</body>
</html>"#,
        profile = state.manifest.profile_name,
        mb = state.manifest.total_bundle_bytes as f64 / (1024.0 * 1024.0),
        app_card = app_card,
        prefix = prefix,
        items_html = items_html
    )
}

fn handle_lan_connection(mut stream: TcpStream, state: &SharedServerState) -> std::io::Result<()> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }

    let mut range_start: Option<u64> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(rest) = lower.strip_prefix("range: bytes=") {
            let start_str = rest.trim().split('-').next().unwrap_or("");
            if let Ok(parsed) = start_str.parse::<u64>() {
                range_start = Some(parsed);
            }
        }
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_uri = parts.next().unwrap_or("");
    if method != "GET" {
        return write_simple_response(
            &mut stream,
            "405 Method Not Allowed",
            "text/plain",
            b"Method Not Allowed",
        );
    }

    let path_only = raw_uri.split('?').next().unwrap_or("");
    let expected_prefix = format!("/pair/{}", state.token);

    if path_only != expected_prefix && !path_only.starts_with(&format!("{expected_prefix}/")) {
        state.rejected_unauthorized.fetch_add(1, Ordering::Relaxed);
        return write_simple_response(
            &mut stream,
            "403 Forbidden",
            "text/plain",
            b"Invalid pairing token",
        );
    }

    state.requests_served.fetch_add(1, Ordering::Relaxed);
    let sub = path_only[expected_prefix.len()..].trim_start_matches('/');

    if sub.is_empty() {
        let html = render_mobile_portal_html(state);
        state
            .bytes_served
            .fetch_add(html.len() as u64, Ordering::Relaxed);
        return write_simple_response(
            &mut stream,
            "200 OK",
            "text/html; charset=utf-8",
            html.as_bytes(),
        );
    }

    if sub == "manifest.json" {
        let manifest_bytes = fs::read(state.bundle_dir.join(PORTER_MANIFEST_FILE))?;
        state
            .bytes_served
            .fetch_add(manifest_bytes.len() as u64, Ordering::Relaxed);
        return write_simple_response(&mut stream, "200 OK", "application/json", &manifest_bytes);
    }

    if let Some(rel_raw) = sub.strip_prefix("file/") {
        let vpath = match VirtualPath::parse(rel_raw) {
            Ok(v) => v,
            Err(_) => {
                return write_simple_response(
                    &mut stream,
                    "400 Bad Request",
                    "text/plain",
                    b"Invalid path",
                );
            }
        };
        if !state.allowed_paths.contains(vpath.as_str()) {
            return write_simple_response(
                &mut stream,
                "404 Not Found",
                "text/plain",
                b"File not in bundle",
            );
        }

        let disk_path = state.bundle_dir.join(vpath.as_str());
        let mut file = match File::open(&disk_path) {
            Ok(f) => f,
            Err(_) => {
                return write_simple_response(
                    &mut stream,
                    "404 Not Found",
                    "text/plain",
                    b"Missing file",
                );
            }
        };
        let total_len = file.metadata()?.len();
        let start = range_start.unwrap_or(0);
        if start > total_len {
            return write_simple_response(
                &mut stream,
                "416 Range Not Satisfiable",
                "text/plain",
                b"Range out of bounds",
            );
        }

        file.seek(SeekFrom::Start(start))?;
        let remaining = total_len - start;
        let hdr = if range_start.is_some() && start < total_len {
            format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {}-{}/{}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                start,
                total_len.saturating_sub(1),
                total_len,
                remaining
            )
        } else {
            format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                remaining
            )
        };
        stream.write_all(hdr.as_bytes())?;

        let mut buf = vec![0u8; LAN_CHUNK_BYTES];
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            stream.write_all(&buf[..n])?;
            state.bytes_served.fetch_add(n as u64, Ordering::Relaxed);
        }
        stream.flush()?;
        return Ok(());
    }

    write_simple_response(&mut stream, "404 Not Found", "text/plain", b"Not Found")
}

fn normalize_pairing_base_url(raw_url: &str) -> String {
    let trimmed = raw_url.trim().trim_end_matches('/');
    trimmed
        .strip_suffix("/manifest.json")
        .unwrap_or(trimmed)
        .to_owned()
}

fn download_verified_lan_file(
    base_pair_url: &str,
    entry: &BundledFileEntry,
    dst_file: &Path,
) -> Result<u64, ArkError> {
    if let Some(parent) = dst_file.parent() {
        fs::create_dir_all(parent)?;
    }
    let part_file = dst_file.with_extension("arklan.part");
    let resume_offset = fs::metadata(&part_file).map(|m| m.len()).unwrap_or(0);
    let url = format!("{base_pair_url}/file/{}", entry.rel_path);

    let agent = ark_packages::build_native_tls_agent(
        Duration::from_secs(10),
        Duration::from_secs(30),
        true,
    );
    let mut req = agent.get(&url);
    if resume_offset > 0 && resume_offset < entry.size_bytes {
        req = req.header("Range", &format!("bytes={resume_offset}-"));
    }

    let mut resp = req
        .call()
        .map_err(|e| ArkError::TransferFailure(format!("LAN fetch failed for {url}: {e}")))?;

    let status = resp.status().as_u16();
    let expected_prefix = format!("bytes {resume_offset}-");
    let valid_partial = status == 206
        && resume_offset > 0
        && resp
            .headers()
            .get("content-range")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|v| v.to_ascii_lowercase().starts_with(&expected_prefix));

    let mut out = if valid_partial {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&part_file)?
    } else {
        File::create(&part_file)?
    };

    let mut body_reader = resp.body_mut().as_reader();
    let mut buf = vec![0u8; LAN_CHUNK_BYTES];
    let mut transferred = 0u64;
    loop {
        let n = body_reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        transferred = transferred.saturating_add(n as u64);
    }
    out.flush()?;
    drop(out);

    let (_, actual_sha256) = hash_file_sha256(&part_file)?;
    if !actual_sha256.eq_ignore_ascii_case(&entry.sha256_hex) {
        let _ = fs::remove_file(&part_file);
        return Err(ArkError::ChecksumMismatch {
            package: entry.rel_path.clone(),
            expected: entry.sha256_hex.clone(),
            actual: actual_sha256,
        });
    }

    fs::rename(&part_file, dst_file)?;
    Ok(transferred)
}

/// Pulls a complete portable bundle over LAN Wi-Fi from a pairing URL (`http://<ip>:<port>/pair/<token>`),
/// resuming partial files via `HTTP 206` and deduplicating already-installed files by SHA-256.
pub fn pull_bundle_over_lan(
    pairing_or_manifest_url: &str,
    dest_data_root: impl AsRef<Path>,
) -> Result<BundleImportReport, ArkError> {
    let base_url = normalize_pairing_base_url(pairing_or_manifest_url);
    let manifest_url = format!("{base_url}/manifest.json");
    let dst_root = dest_data_root.as_ref();
    fs::create_dir_all(dst_root)?;

    let agent = ark_packages::build_native_tls_agent(
        Duration::from_secs(10),
        Duration::from_secs(25),
        true,
    );
    let mut resp = agent.get(&manifest_url).call().map_err(|e| {
        ArkError::TransferFailure(format!("failed to fetch LAN manifest {manifest_url}: {e}"))
    })?;
    let raw_json = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| ArkError::TransferFailure(e.to_string()))?;

    let manifest: PortableBundleManifest =
        serde_json::from_str(&raw_json).map_err(|e| ArkError::InvalidManifest(e.to_string()))?;
    if manifest.bundle_version != PORTER_BUNDLE_VERSION {
        return Err(ArkError::UnsupportedFormat {
            format: "ark-porter-bundle",
            detail: format!("unsupported bundle_version {}", manifest.bundle_version),
        });
    }
    for entry in manifest.all_files() {
        let _ = VirtualPath::parse(&entry.rel_path)?;
    }

    let mut copied_files = 0usize;
    let mut skipped_identical_files = 0usize;
    let mut bytes_copied = 0u64;
    let mut bytes_saved_by_dedup = 0u64;

    let mut pull_entry =
        |entry: &BundledFileEntry, target_rel: &str| -> Result<PathBuf, ArkError> {
            let clean_dst = VirtualPath::parse(target_rel)?;
            let dst_file = dst_root.join(clean_dst.as_str());

            if let Ok(meta) = fs::metadata(&dst_file)
                && meta.is_file()
                && meta.len() == entry.size_bytes
                && let Ok((_, existing_hash)) = hash_file_sha256(&dst_file)
                && existing_hash.eq_ignore_ascii_case(&entry.sha256_hex)
            {
                skipped_identical_files += 1;
                bytes_saved_by_dedup = bytes_saved_by_dedup.saturating_add(entry.size_bytes);
                return Ok(dst_file);
            }

            let dl_bytes = download_verified_lan_file(&base_url, entry, &dst_file)?;
            copied_files += 1;
            bytes_copied = bytes_copied.saturating_add(dl_bytes);
            Ok(dst_file)
        };

    let app_installer_staged_at = if let Some(app) = &manifest.app_installer {
        Some(pull_entry(
            app,
            &format!("porter-installers/{}", app.rel_path),
        )?)
    } else {
        None
    };

    let mut imported_packages = Vec::new();
    for pkg in &manifest.packages {
        let _ = pull_entry(&pkg.archive_file, &pkg.archive_file.rel_path)?;
        for idx in &pkg.index_files {
            let _ = pull_entry(idx, &idx.rel_path)?;
        }
        imported_packages.push(pkg.package_id.clone());
    }

    for v in &manifest.vault_files {
        let _ = pull_entry(v, &v.rel_path)?;
    }

    for l in &manifest.learn_files {
        let target_rel = if l.rel_path == "learn/learn.sqlite" {
            "vault/learn.sqlite"
        } else {
            l.rel_path.as_str()
        };
        let _ = pull_entry(l, target_rel)?;
    }

    let profiles_dir = dst_root.join("profiles");
    fs::create_dir_all(&profiles_dir)?;
    let receipt_name = format!("{}.json", sanitize_slug(manifest.profile_id.as_str()));
    fs::write(profiles_dir.join(receipt_name), raw_json.as_bytes())?;

    Ok(BundleImportReport {
        profile_id: manifest.profile_id,
        profile_name: manifest.profile_name,
        target_device: manifest.target_device,
        recommended_resource_mode: manifest.recommended_resource_mode,
        enabled_modules: manifest.enabled_modules,
        copied_files,
        skipped_identical_files,
        bytes_copied,
        bytes_saved_by_dedup,
        imported_packages,
        app_installer_staged_at,
    })
}
