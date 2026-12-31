<script lang="ts">
  import { onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    AnnotationRecord,
    BacklinkRecord,
    EntrySummary,
    ExtractedDocLink,
    FusedSearchResult,
    MotionTier,
    NormalizedDocument,
    ReaderFontFamily,
    ReadingProgressRecord,
    SavedNoteSummary,
    TileTab,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    tab: TileTab;
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { tab, motionTier, onRefreshEngine }: Props = $props();

  let doc = $state<NormalizedDocument | null>(null);
  let annotations = $state<AnnotationRecord[]>([]);
  let backlinks = $state<BacklinkRecord[]>([]);
  let loadError = $state<string | null>(null);

  let showConnections = $state(true);
  let showTypography = $state(false);
  let typoWrapEl = $state<HTMLDivElement | null>(null);
  let toast = $state<string | null>(null);

  // Real Offline Speech Synthesis (TTS) & Cross-Lookup state
  let isSpeaking = $state(false);
  let showLookupModal = $state(false);
  let lookupTerm = $state("");
  let lookupHits = $state<FusedSearchResult[]>([]);
  let lookupLoading = $state(false);

  const activeBookmark = $derived(annotations.find((a) => a.kind === "bookmark") ?? null);

  function stopSpeech() {
    if (typeof window !== "undefined" && "speechSynthesis" in window) {
      window.speechSynthesis.cancel();
    }
    isSpeaking = false;
  }

  onDestroy(() => {
    stopSpeech();
  });

  function speakTextOffline(rawText: string) {
    if (typeof window === "undefined" || !("speechSynthesis" in window)) {
      notify("System offline speech synthesis is unavailable on this WebView.");
      return;
    }
    const clean = rawText.replace(/\s+/g, " ").trim();
    if (!clean) return;
    window.speechSynthesis.cancel();
    const utter = new SpeechSynthesisUtterance(clean.slice(0, 12000));
    utter.onend = () => {
      isSpeaking = false;
    };
    utter.onerror = () => {
      isSpeaking = false;
    };
    isSpeaking = true;
    window.speechSynthesis.speak(utter);
    menuPos = null;
    notify("Reading aloud offline…");
  }

  function toggleReadArticleAloud() {
    if (isSpeaking) {
      stopSpeech();
      notify("Stopped reading aloud");
      return;
    }
    const bodyText = articleEl?.querySelector(".prose")?.textContent ?? doc?.title ?? "";
    speakTextOffline(bodyText);
  }

  async function runInlineLookup(termOverride?: string) {
    const term = (termOverride ?? selectionQuote).trim();
    if (!term) return;
    lookupTerm = term;
    showLookupModal = true;
    lookupLoading = true;
    menuPos = null;
    try {
      lookupHits = await invoke<FusedSearchResult[]>("search_knowledge", {
        text: term,
        mode: "hybrid",
        limit: 8,
      });
    } catch {
      lookupHits = [];
    } finally {
      lookupLoading = false;
    }
  }

  // Floating text-selection menu state
  let selectionQuote = $state("");
  let menuPos = $state<{ x: number; y: number } | null>(null);
  let showCardModal = $state(false);
  let cardFront = $state("");
  let cardBack = $state("");

  let articleEl = $state<HTMLElement | null>(null);

  // In-article Ctrl+F word finder state
  let findOpen = $state(false);
  let findQuery = $state("");
  let findCount = $state(0);
  let findIndex = $state(0);
  let findInputEl = $state<HTMLInputElement | null>(null);
  let rawHtmlBase = "";
  let scrollProgressPct = $state(0);
  let activeHeadingText = $state("");
  let progressSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let restoringScroll = false;

  const readingTimeMins = $derived.by(() => {
    if (!doc) return 0;
    const plain = doc.safe_html.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim();
    if (!plain) return 1;
    const words = plain.split(" ").length;
    return Math.max(1, Math.round(words / 210));
  });

  function scrollToTop() {
    articleEl?.scrollTo({ top: 0, behavior: "smooth" });
  }

  function printDocument() {
    window.print();
  }

  /** Marks every saved Highlight quote directly inside the rendered article DOM like a real book highlighter! */
  function applyInlineSavedHighlights() {
    if (!articleEl || !doc || findQuery.trim()) return;
    const htmlHost = articleEl.querySelector(".doc-html");
    if (!htmlHost) return;
    htmlHost.innerHTML = rawHtmlBase || doc.safe_html;

    const quotes = annotations
      .filter((a) => a.kind === "highlight" && a.selected_quote && a.selected_quote.trim().length >= 3)
      .map((a) => a.selected_quote!.trim());
    if (quotes.length === 0) return;

    const walker = document.createTreeWalker(htmlHost, NodeFilter.SHOW_TEXT);
    const textNodes: Text[] = [];
    let cur: Node | null = walker.nextNode();
    while (cur) {
      if (cur.nodeType === Node.TEXT_NODE && cur.nodeValue && cur.nodeValue.trim().length >= 3) {
        textNodes.push(cur as Text);
      }
      cur = walker.nextNode();
    }

    for (const quote of quotes) {
      const snippet = quote.length > 140 ? quote.slice(0, 140) : quote;
      const lowerNeedle = snippet.toLowerCase();
      for (let i = 0; i < textNodes.length; i += 1) {
        const tn = textNodes[i];
        if (!tn.isConnected) continue;
        const val = tn.nodeValue ?? "";
        const idx = val.toLowerCase().indexOf(lowerNeedle);
        if (idx === -1) continue;

        const frag = document.createDocumentFragment();
        if (idx > 0) frag.appendChild(document.createTextNode(val.slice(0, idx)));
        const mark = document.createElement("mark");
        mark.className = "ark-saved-highlight";
        mark.textContent = val.slice(idx, idx + snippet.length);
        frag.appendChild(mark);
        if (idx + snippet.length < val.length) {
          frag.appendChild(document.createTextNode(val.slice(idx + snippet.length)));
        }
        tn.parentNode?.replaceChild(frag, tn);
        break;
      }
    }
  }

  function handleArticleScroll() {
    if (!articleEl || !doc || restoringScroll) return;
    const maxScroll = Math.max(1, articleEl.scrollHeight - articleEl.clientHeight);
    const ratio = Math.min(1, Math.max(0, articleEl.scrollTop / maxScroll));
    scrollProgressPct = Math.round(ratio * 100);

    if (articleEl.scrollTop > 120) {
      const headings = articleEl.querySelectorAll<HTMLElement>(
        ".doc-html h1[id], .doc-html h2[id], .doc-html h3[id]",
      );
      let currentTitle = "";
      const threshold = articleEl.scrollTop + 90;
      for (const h of headings) {
        if (h.offsetTop <= threshold) {
          currentTitle = (h.textContent ?? "").trim();
        } else {
          break;
        }
      }
      activeHeadingText = currentTitle;
    } else {
      activeHeadingText = "";
    }

    if (progressSaveTimer) clearTimeout(progressSaveTimer);
    if (ratio < 0.015 && scrollProgressPct === 0) return;

    const pkgId = doc.package_id;
    const entryPath = doc.entry_path;
    const title = doc.title;
    progressSaveTimer = setTimeout(() => {
      void invoke("save_reading_progress_cmd", {
        packageId: pkgId,
        entryPath,
        title,
        scrollRatio: Number(ratio.toFixed(4)),
        headingAnchor: null,
      }).catch(() => {});
    }, 450);
  }

  async function saveLookupHitAsFlashcard(term: string, hit: FusedSearchResult) {
    const cleanDef = hit.snippet.replace(/<\/?b>/gi, "").trim();
    try {
      await invoke("create_flashcard", {
        deckName: "Vocabulary & Lookup",
        frontPrompt: term,
        backAnswer: `${cleanDef} (${hit.title})`,
        sourcePackageId: hit.package_id,
        sourceEntryPath: hit.entry_path,
        sourceQuote: cleanDef.slice(0, 260),
      });
      await onRefreshEngine();
      notify(`Saved "${term}" to Vocabulary & Lookup deck`);
    } catch (err) {
      notify(String(err));
    }
  }

  function clearFindHighlights() {
    findCount = 0;
    findIndex = 0;
    applyInlineSavedHighlights();
  }

  function applyFindHighlights(queryStr: string, jumpIdx = 0) {
    if (!articleEl || !doc) return;
    const htmlHost = articleEl.querySelector(".doc-html");
    if (!htmlHost) return;
    if (!rawHtmlBase) rawHtmlBase = doc.safe_html;
    htmlHost.innerHTML = rawHtmlBase;

    const needle = queryStr.trim();
    if (!needle) {
      findCount = 0;
      findIndex = 0;
      return;
    }

    const escaped = needle.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
    const regex = new RegExp(escaped, "gi");
    const walker = document.createTreeWalker(htmlHost, NodeFilter.SHOW_TEXT);
    const textNodes: Text[] = [];
    let current: Node | null = walker.nextNode();
    while (current) {
      if (current.nodeType === Node.TEXT_NODE && current.nodeValue?.trim()) {
        textNodes.push(current as Text);
      }
      current = walker.nextNode();
    }

    const marks: HTMLElement[] = [];
    for (const tn of textNodes) {
      const txt = tn.nodeValue ?? "";
      regex.lastIndex = 0;
      if (!regex.test(txt)) continue;
      regex.lastIndex = 0;
      const frag = document.createDocumentFragment();
      let lastPos = 0;
      let match = regex.exec(txt);
      while (match) {
        if (match.index > lastPos) {
          frag.appendChild(document.createTextNode(txt.slice(lastPos, match.index)));
        }
        const m = document.createElement("mark");
        m.className = "ark-find-hit";
        m.textContent = match[0];
        frag.appendChild(m);
        marks.push(m);
        lastPos = match.index + match[0].length;
        match = regex.exec(txt);
      }
      if (lastPos < txt.length) {
        frag.appendChild(document.createTextNode(txt.slice(lastPos)));
      }
      tn.parentNode?.replaceChild(frag, tn);
    }

    findCount = marks.length;
    if (marks.length > 0) {
      const idx = ((jumpIdx % marks.length) + marks.length) % marks.length;
      findIndex = idx;
      marks[idx].classList.add("active");
      marks[idx].scrollIntoView({ behavior: "smooth", block: "center" });
    } else {
      findIndex = 0;
    }
  }

  function stepFind(delta: 1 | -1) {
    if (!articleEl || findCount === 0) return;
    const marks = Array.from(articleEl.querySelectorAll<HTMLElement>(".doc-html mark.ark-find-hit"));
    if (marks.length === 0) return;
    marks[findIndex]?.classList.remove("active");
    findIndex = (findIndex + delta + marks.length) % marks.length;
    marks[findIndex].classList.add("active");
    marks[findIndex].scrollIntoView({ behavior: "smooth", block: "center" });
  }

  function openFindBar() {
    findOpen = true;
    setTimeout(() => {
      findInputEl?.focus();
      findInputEl?.select();
    }, 20);
  }

  function closeFindBar() {
    findOpen = false;
    findQuery = "";
    clearFindHighlights();
  }

  $effect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "f") {
        e.preventDefault();
        openFindBar();
      } else if (e.key === "Escape") {
        if (findOpen) closeFindBar();
        if (showTypography) showTypography = false;
        if (showLookupModal) showLookupModal = false;
      }
    };
    const onDocDown = (e: MouseEvent) => {
      if (showTypography && typoWrapEl && !typoWrapEl.contains(e.target as Node)) {
        showTypography = false;
      }
    };
    window.addEventListener("keydown", onKey);
    document.addEventListener("mousedown", onDocDown);
    return () => {
      window.removeEventListener("keydown", onKey);
      document.removeEventListener("mousedown", onDocDown);
    };
  });

  function notify(msg: string) {
    toast = msg;
    setTimeout(() => {
      if (toast === msg) toast = null;
    }, 2400);
  }

  async function loadCurrentDocument(pkgId: string, entryPath: string) {
    stopSpeech();
    showLookupModal = false;
    loadError = null;
    try {
      const loaded = await invoke<NormalizedDocument>("open_package_document", {
        packageId: pkgId,
        entryPath,
      });
      doc = loaded;
      rawHtmlBase = loaded.safe_html;
      findCount = 0;
      findIndex = 0;
      workspaceStore.updateTabTitle(tab.id, loaded.title);

      const [annList, blList, savedProg] = await Promise.all([
        invoke<AnnotationRecord[]>("list_document_annotations", {
          packageId: loaded.package_id,
          entryPath: loaded.entry_path,
        }),
        invoke<BacklinkRecord[]>("get_vault_backlinks", {
          targetRef: loaded.title,
        }),
        invoke<ReadingProgressRecord | null>("get_reading_progress_cmd", {
          packageId: loaded.package_id,
          entryPath: loaded.entry_path,
        }).catch(() => null),
      ]);
      annotations = annList;
      backlinks = blList;

      queueMicrotask(() => {
        applyInlineSavedHighlights();
        if (!articleEl) return;
        if (savedProg && savedProg.scroll_ratio > 0.03) {
          restoringScroll = true;
          const maxScroll = Math.max(0, articleEl.scrollHeight - articleEl.clientHeight);
          articleEl.scrollTop = Math.round(maxScroll * savedProg.scroll_ratio);
          scrollProgressPct = Math.round(savedProg.scroll_ratio * 100);
          setTimeout(() => {
            restoringScroll = false;
          }, 120);
        } else {
          articleEl.scrollTop = 0;
          scrollProgressPct = 0;
        }
      });
    } catch (err) {
      loadError = String(err);
    }
  }

  $effect(() => {
    if (tab.packageId && tab.entryPath !== undefined) {
      void loadCurrentDocument(tab.packageId, tab.entryPath);
    }
  });

  function checkTextSelection() {
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || !articleEl) {
      menuPos = null;
      return;
    }
    const text = sel.toString().trim();
    if (text.length < 2 || !articleEl.contains(sel.anchorNode)) {
      menuPos = null;
      return;
    }
    const range = sel.getRangeAt(0);
    const rect = range.getBoundingClientRect();
    const hostRect = articleEl.getBoundingClientRect();
    selectionQuote = text;
    menuPos = {
      x: Math.max(16, Math.min(hostRect.width - 290, rect.left - hostRect.left)),
      y: Math.max(8, rect.top - hostRect.top - 44),
    };
  }

  async function toggleBookmark() {
    if (!doc) return;
    if (activeBookmark) {
      await removeAnnotation(activeBookmark.annotation_id);
      notify("Removed bookmark");
      return;
    }
    await addHighlight("bookmark");
  }

  async function removeAnnotation(annotationId: number) {
    if (!doc) return;
    try {
      await invoke("delete_document_annotation", { annotationId });
      annotations = await invoke<AnnotationRecord[]>("list_document_annotations", {
        packageId: doc.package_id,
        entryPath: doc.entry_path,
      });
      queueMicrotask(() => applyInlineSavedHighlights());
    } catch (err) {
      notify(String(err));
    }
  }

  async function addHighlight(kind: "highlight" | "bookmark") {
    if (!doc) return;
    try {
      await invoke("add_document_annotation", {
        packageId: doc.package_id,
        entryPath: doc.entry_path,
        kind,
        selectedQuote: kind === "highlight" ? selectionQuote : null,
        noteBody: null,
      });
      annotations = await invoke<AnnotationRecord[]>("list_document_annotations", {
        packageId: doc.package_id,
        entryPath: doc.entry_path,
      });
      queueMicrotask(() => applyInlineSavedHighlights());
      menuPos = null;
      window.getSelection()?.removeAllRanges();
      notify(kind === "bookmark" ? "Bookmarked article" : "Saved highlight");
    } catch (err) {
      notify(String(err));
    }
  }

  function openQuickCardCreator() {
    cardFront = doc ? `From "${doc.title}":` : "Explain concept:";
    cardBack = selectionQuote;
    showCardModal = true;
    menuPos = null;
  }

  async function saveFlashcardFromQuote() {
    if (!doc || !cardFront.trim() || !cardBack.trim()) return;
    try {
      await invoke("create_flashcard", {
        deckName: "Reader Deck",
        frontPrompt: cardFront.trim(),
        backAnswer: cardBack.trim(),
        sourcePackageId: doc.package_id,
        sourceEntryPath: doc.entry_path,
        sourceQuote: selectionQuote || null,
      });
      showCardModal = false;
      await onRefreshEngine();
      notify("Created FSRS flashcard");
    } catch (err) {
      notify(String(err));
    }
  }

  async function quoteIntoVaultNote() {
    if (!doc || !selectionQuote) return;
    const slug = `quotes/${doc.title.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "") || "excerpt"}`;
    const body = `> ${selectionQuote}\n\nSource: [[${doc.title}]] (\`${doc.package_id}\`)`;
    try {
      const saved = await invoke<{ entry_path: string; title: string }>("save_vault_note", {
        noteRelPath: slug,
        title: `Excerpt · ${doc.title}`,
        markdownBody: body,
      });
      menuPos = null;
      await onRefreshEngine();
      workspaceStore.openView("vault", { notePath: saved.entry_path, inSplit: "row" });
    } catch (err) {
      notify(String(err));
    }
  }

  async function copySelection() {
    await navigator.clipboard.writeText(selectionQuote).catch(() => {});
    menuPos = null;
    notify("Copied to clipboard");
  }

  function scrollToAnchor(anchorId: string) {
    if (!articleEl) return;
    const clean = decodeURIComponent(anchorId.replace(/^#/, ""));
    const target = articleEl.querySelector(`[id="${CSS.escape(clean)}"]`);
    if (target) {
      target.scrollIntoView({ behavior: "smooth", block: "start" });
    }
  }

  function foldName(s: string): string {
    return s
      .trim()
      .replace(/_/g, " ")
      .replace(/\.md$/i, "")
      .replace(/İ/g, "i")
      .replace(/ı/g, "i")
      .toLowerCase();
  }

  /** Universal smart link resolver supporting [[WikiLinks]], relative .md paths, ZIM/EPUB paths, and auto-note creation! */
  async function resolveAndNavigateLink(
    targetRaw: string,
    kind: "wiki" | "entry",
    mode: "current" | "tab" | "split",
  ) {
    if (!doc) return;
    const decoded = decodeURIComponent(targetRaw).trim();
    const humanTarget = decoded.replace(/_/g, " ").trim();

    // 1. For internal relative entries (e.g. `./other.md` or `other` or `A/Linux`), try opening directly in current package
    const curDir = doc.entry_path.includes("/")
      ? doc.entry_path.slice(0, doc.entry_path.lastIndexOf("/"))
      : "";
    const cleanedRel = decoded.replace(/^\.\//, "");
    const candidates = Array.from(
      new Set(
        [
          cleanedRel,
          `${cleanedRel}.md`,
          curDir ? `${curDir}/${cleanedRel}` : "",
          curDir ? `${curDir}/${cleanedRel}.md` : "",
          `notes/${cleanedRel}`,
          `notes/${cleanedRel}.md`,
          `${cleanedRel}/index.md`,
        ].filter(Boolean),
      ),
    );
    if (kind === "entry" || doc.package_id !== "ark:pkg:user.vault") {
      for (const candidate of candidates) {
        try {
          const found = await invoke<NormalizedDocument>("open_package_document", {
            packageId: doc.package_id,
            entryPath: candidate,
          });
          workspaceStore.openDocument(found.package_id, found.entry_path, found.title, mode);
          return;
        } catch {}
      }
    }

    // 1b. If inside a mounted external package/folder, match against its entry list by folded title or filename
    if (doc.package_id !== "ark:pkg:user.vault") {
      try {
        const pkgEntries = await invoke<EntrySummary[]>("list_package_entries", {
          packageId: doc.package_id,
          offset: 0,
          limit: 500,
        });
        const needle = foldName(humanTarget);
        const baseNeedle = needle.split("/").pop() ?? needle;
        const hit = pkgEntries.find((e) => {
          const tFold = foldName(e.title);
          const pFold = foldName(e.entry_path);
          const bFold = pFold.split("/").pop() ?? pFold;
          return tFold === needle || pFold === needle || bFold === baseNeedle;
        });
        if (hit) {
          workspaceStore.openDocument(doc.package_id, hit.entry_path, hit.title, mode);
          return;
        }
      } catch {}
    }

    // 2. Check Personal Vault notes by title or filename (handles Cyrillic, Turkish İ, underscores, folders)
    try {
      const vaultNotes = await invoke<SavedNoteSummary[]>("list_vault_notes");
      const needle = foldName(humanTarget);
      const baseNeedle = needle.split("/").pop() ?? needle;
      const matchedNote = vaultNotes.find((n) => {
        const titleFold = foldName(n.title);
        const pathFold = foldName(n.entry_path);
        const basePath = pathFold.split("/").pop() ?? pathFold;
        return (
          titleFold === needle ||
          pathFold === needle ||
          basePath === baseNeedle ||
          titleFold.startsWith(needle)
        );
      });
      if (matchedNote) {
        workspaceStore.openDocument(
          "ark:pkg:user.vault",
          matchedNote.entry_path,
          matchedNote.title,
          mode,
        );
        return;
      }
    } catch {}

    // 3. Search across all mounted packages via Hybrid RRF search
    try {
      const hits = await invoke<{ package_id: string; entry_path: string; title: string }[]>(
        "search_knowledge",
        {
          text: humanTarget,
          mode: "hybrid",
          limit: 5,
        },
      );
      const needle = foldName(humanTarget);
      const best =
        hits.find((h) => foldName(h.title) === needle) ??
        hits.find((h) => foldName(h.title).includes(needle)) ??
        hits[0];
      if (best) {
        workspaceStore.openDocument(best.package_id, best.entry_path, best.title, mode);
        return;
      }
    } catch {}

    // 4. Obsidian-style WikiLink auto-creation: if clicking [[New Topic]] that doesn't exist yet, create & open it!
    if (kind === "wiki" && humanTarget.length > 0) {
      try {
        const slug = humanTarget
          .toLowerCase()
          .replace(/[^a-z0-9а-яё_-]+/gi, "-")
          .replace(/^-|-$/g, "") || `note-${Date.now().toString(36)}`;
        const created = await invoke<SavedNoteSummary>("save_vault_note", {
          noteRelPath: `notes/${slug}`,
          title: humanTarget,
          markdownBody: `# ${humanTarget}\n\nLinked from [[${doc.title}]].\n`,
        });
        await onRefreshEngine();
        notify(`Created linked note "${humanTarget}"`);
        workspaceStore.openDocument("ark:pkg:user.vault", created.entry_path, created.title, mode);
        return;
      } catch {}
    }

    notify(`Target "${humanTarget}" was not found in mounted archives.`);
  }

  async function handleBodyClick(e: MouseEvent) {
    const anchor = (e.target as HTMLElement | null)?.closest("a");
    if (!anchor || !doc) return;

    const mode = e.shiftKey ? "split" : e.ctrlKey || e.metaKey ? "tab" : "current";
    const wikiAttr = anchor.getAttribute("data-ark-wiki");
    if (wikiAttr) {
      e.preventDefault();
      await resolveAndNavigateLink(wikiAttr, "wiki", mode);
      return;
    }

    const entryAttr = anchor.getAttribute("data-ark-entry");
    if (entryAttr) {
      e.preventDefault();
      await resolveAndNavigateLink(entryAttr, "entry", mode);
      return;
    }

    const rawHref = anchor.getAttribute("href") ?? "";
    if (!rawHref) return;

    if (rawHref.startsWith("#wiki:")) {
      e.preventDefault();
      await resolveAndNavigateLink(rawHref.slice(6), "wiki", mode);
    } else if (rawHref.startsWith("#entry:")) {
      e.preventDefault();
      await resolveAndNavigateLink(rawHref.slice(7), "entry", mode);
    } else if (rawHref.startsWith("#")) {
      e.preventDefault();
      scrollToAnchor(rawHref);
    } else if (/^https?:\/\//i.test(rawHref)) {
      e.preventDefault();
      await navigator.clipboard.writeText(rawHref).catch(() => {});
      notify(`External URL copied to clipboard: ${rawHref}`);
    } else {
      e.preventDefault();
      await resolveAndNavigateLink(rawHref, "entry", mode);
    }
  }

  function handleDrawerLink(lnk: ExtractedDocLink, e: MouseEvent) {
    const mode = e.shiftKey ? "split" : "current";
    if (lnk.kind === "wiki_concept") {
      void resolveAndNavigateLink(lnk.target, "wiki", mode);
    } else if (lnk.kind === "internal_entry") {
      void resolveAndNavigateLink(lnk.target, "entry", mode);
    } else {
      void navigator.clipboard.writeText(lnk.target);
      notify("External URL copied to clipboard");
    }
  }
</script>

<div class="reader-shell">
  <div class="reader-toolbar">
    <div class="doc-prov">
      {#if doc}
        <ArkIcon
          name={doc.provenance.format === "zim"
            ? "src-wiki"
            : doc.provenance.format === "pdf"
              ? "src-pdf"
              : doc.provenance.format === "epub"
                ? "src-book"
                : "src-note"}
          size={15}
          {motionTier}
        />
        <span>{doc.provenance.source_title}</span>
        {#if doc.provenance.license}
          <span class="lic-badge ark-mono">{doc.provenance.license}</span>
        {/if}
        {#if readingTimeMins > 0 && !themeStore.isMobile}
          <span class="read-time-pill ark-mono">~{readingTimeMins} min</span>
        {/if}
        {#if activeHeadingText && !themeStore.isMobile}
          <span class="active-sec-crumb" title={activeHeadingText}>· {activeHeadingText}</span>
        {/if}
      {/if}
    </div>

    <div class="reader-actions">
      {#if doc && doc.package_id === "ark:pkg:user.vault"}
        <button
          type="button"
          title="Edit Note in Vault"
          onclick={() => workspaceStore.openView("vault", { notePath: doc!.entry_path, inSplit: "row" })}
        >
          <ArkIcon name="ui-edit" size={15} {motionTier} />
        </button>
      {/if}

      <button type="button" title="Find in Article (Ctrl+F)" onclick={openFindBar}>
        <ArkIcon name="act-search" size={15} {motionTier} />
      </button>

      <button
        type="button"
        class={[isSpeaking && "active-btn"]}
        title={isSpeaking ? "Stop Reading Aloud" : "Read Article Aloud (Offline Voice)"}
        onclick={toggleReadArticleAloud}
      >
        <ArkIcon name={isSpeaking ? "ui-close" : "act-play"} size={15} {motionTier} />
      </button>

      <button
        type="button"
        class={[activeBookmark !== null && "active-bookmark"]}
        title={activeBookmark ? "Remove Bookmark" : "Bookmark Article"}
        onclick={toggleBookmark}
      >
        <ArkIcon name="act-bookmark" size={15} {motionTier} />
      </button>

      {#if doc}
        <button
          type="button"
          title="Jump to Knowledge Graph in Library"
          onclick={() =>
            workspaceStore.openView("library", {
              subTab: "graph",
              initialQuery: doc!.title,
              inSplit: "row",
            })}
        >
          <ArkIcon name="act-graph-jump" size={15} {motionTier} />
        </button>
      {/if}

      <div bind:this={typoWrapEl} class="typo-wrap">
        <button
          type="button"
          title="Typography & Reading Comfort"
          onclick={() => (showTypography = !showTypography)}
        >
          <ArkIcon name="act-font-size" size={15} {motionTier} />
        </button>

        {#if showTypography}
          <div class="typo-popover">
            <div class="font-tabs">
              {#each [
                { id: "sans", label: "Sans" },
                { id: "serif", label: "Serif" },
                { id: "mono", label: "Mono" },
              ] as f}
                <button
                  type="button"
                  class={[themeStore.config.readerFont === f.id && "active"]}
                  onclick={() => themeStore.setReaderFont(f.id as ReaderFontFamily)}
                >
                  {f.label}
                </button>
              {/each}
            </div>
            <label>
              <span>Font Size: <b>{themeStore.config.readerFontSizePx}px</b></span>
              <input
                type="range"
                min="13"
                max="22"
                bind:value={themeStore.config.readerFontSizePx}
                oninput={() => themeStore.persistAndApply()}
              />
            </label>
            <label>
              <span>Column Width: <b>{themeStore.config.readerMaxWidthCh}ch</b></span>
              <input
                type="range"
                min="52"
                max="96"
                bind:value={themeStore.config.readerMaxWidthCh}
                oninput={() => themeStore.persistAndApply()}
              />
            </label>
          </div>
        {/if}
      </div>

      <button
        type="button"
        title="Print or Save as Clean PDF"
        onclick={printDocument}
      >
        <ArkIcon name="act-export" size={15} {motionTier} />
      </button>

      <button
        type="button"
        class={[showConnections && "active-btn"]}
        title="Toggle Outline & Knowledge Connections"
        onclick={() => (showConnections = !showConnections)}
      >
        <ArkIcon name="act-toc" size={15} {motionTier} />
      </button>
    </div>
  </div>

  {#if findOpen}
    <div class="find-bar">
      <ArkIcon name="act-search" size={14} motionTier="off" />
      <input
        bind:this={findInputEl}
        bind:value={findQuery}
        oninput={() => applyFindHighlights(findQuery, 0)}
        onkeydown={(e) => {
          if (e.key === "Enter") {
            e.preventDefault();
            stepFind(e.shiftKey ? -1 : 1);
          } else if (e.key === "Escape") {
            closeFindBar();
          }
        }}
        placeholder="Find word or phrase in article…"
      />
      <span class="find-count ark-mono">
        {findCount > 0 ? `${findIndex + 1} / ${findCount}` : findQuery ? "0 / 0" : ""}
      </span>
      <button type="button" title="Previous match (Shift+Enter)" onclick={() => stepFind(-1)}>↑</button>
      <button type="button" title="Next match (Enter)" onclick={() => stepFind(1)}>↓</button>
      <button type="button" title="Close (Esc)" onclick={closeFindBar}>✕</button>
    </div>
  {/if}

  {#if toast}
    <div class="toast">{toast}</div>
  {/if}

  {#if scrollProgressPct > 0}
    <div class="reading-progress-track" title="{scrollProgressPct}% read">
      <div class="reading-progress-fill" style="width: {scrollProgressPct}%"></div>
    </div>
  {/if}

  <div class="reader-body">
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <article
      bind:this={articleEl}
      class="prose-stage"
      onscroll={handleArticleScroll}
      onmouseup={checkTextSelection}
      onclick={handleBodyClick}
    >
      {#if menuPos}
        <div
          class="selection-menu"
          role="toolbar"
          tabindex="-1"
          style="left: {menuPos.x}px; top: {menuPos.y}px;"
          onmousedown={(e) => e.preventDefault()}
        >
          <button type="button" title="Highlight Quote" onclick={() => addHighlight("highlight")}>
            <ArkIcon name="act-highlight" size={14} {motionTier} />
            Highlight
          </button>
          <button type="button" title="Create FSRS Flashcard" onclick={openQuickCardCreator}>
            <ArkIcon name="act-card-create" size={14} {motionTier} />
            Card
          </button>
          <button type="button" title="Quote into Vault Note" onclick={quoteIntoVaultNote}>
            <ArkIcon name="src-note" size={14} {motionTier} />
            Note
          </button>
          <button type="button" title="Copy Text" onclick={copySelection}>
            <ArkIcon name="ui-copy" size={14} {motionTier} />
          </button>
          <span class="slot-sep"></span>
          <button
            type="button"
            title="Cross-lookup selected phrase across all mounted dictionaries, wikis & notes"
            onclick={() => void runInlineLookup()}
          >
            <ArkIcon name="act-search" size={13} {motionTier} />
            Lookup
          </button>
          <button
            type="button"
            title="Read selected text aloud using offline OS voice"
            onclick={() => speakTextOffline(selectionQuote)}
          >
            <ArkIcon name="act-play" size={13} {motionTier} />
            Speak
          </button>
        </div>
      {/if}

      {#if showLookupModal}
        <div class="inline-card-creator">
          <div class="creator-head">
            <strong>Cross-Archive Lookup · “{lookupTerm}”</strong>
            <button type="button" onclick={() => (showLookupModal = false)}>
              <ArkIcon name="ui-close" size={14} {motionTier} />
            </button>
          </div>
          {#if lookupLoading}
            <small style="color:var(--ark-ink-muted)">Searching dictionaries, wikis &amp; notes…</small>
          {:else if lookupHits.length === 0}
            <small style="color:var(--ark-ink-muted)">No other occurrences found in mounted packages.</small>
          {:else}
            <div class="lookup-hits">
              {#each lookupHits as hit}
                <div class="lookup-row">
                  <div style="flex:1;min-width:0">
                    <div style="display:flex;align-items:center;gap:6px">
                      <strong>{hit.title}</strong>
                      <span class="ark-mono" style="font-size:10.5px;color:var(--ark-ink-muted)">
                        {hit.package_id.replace("ark:pkg:", "")}
                      </span>
                    </div>
                    <div class="lookup-snip">{@html hit.snippet}</div>
                  </div>
                  <div style="display:flex;gap:5px;flex-shrink:0">
                    <button
                      type="button"
                      class="ark-btn"
                      style="font-size:11.5px;padding:4px 8px"
                      title="Save definition to Vocabulary & Lookup FSRS deck"
                      onclick={() => void saveLookupHitAsFlashcard(lookupTerm, hit)}
                    >
                      + Card
                    </button>
                    <button
                      type="button"
                      class="ark-btn"
                      style="font-size:11.5px;padding:4px 9px"
                      onclick={() =>
                        workspaceStore.openDocument(
                          hit.package_id,
                          hit.entry_path,
                          hit.title,
                          themeStore.isMobile ? "current" : "split",
                        )}
                    >
                      Open
                    </button>
                  </div>
                </div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}

      {#if showCardModal}
        <div class="inline-card-creator">
          <div class="creator-head">
            <strong>New FSRS Flashcard from Source Quote</strong>
            <button type="button" onclick={() => (showCardModal = false)}>
              <ArkIcon name="ui-close" size={14} {motionTier} />
            </button>
          </div>
          <input bind:value={cardFront} placeholder="Question / Prompt" />
          <textarea bind:value={cardBack} rows="3" placeholder="Answer"></textarea>
          <div style="display:flex;justify-content:flex-end;gap:8px">
            <button type="button" class="ark-btn" onclick={() => (showCardModal = false)}>Cancel</button>
            <button type="button" class="ark-btn-primary" onclick={saveFlashcardFromQuote}>
              Save to FSRS Deck
            </button>
          </div>
        </div>
      {/if}

      {#if loadError}
        <div class="err-box">{loadError}</div>
      {:else if doc}
        <div class="prose">
          <h1 class="doc-title">{doc.title}</h1>
          <div class="doc-html">{@html doc.safe_html}</div>
        </div>
      {/if}
    </article>

    {#if scrollProgressPct > 18}
      <button
        type="button"
        class="scroll-top-btn"
        title="Back to top"
        onclick={scrollToTop}
      >
        ↑ Top
      </button>
    {/if}

    {#if showConnections && doc}
      {#if themeStore.isMobile}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div class="conn-backdrop" onclick={() => (showConnections = false)}></div>
      {/if}
      <aside class={["conn-drawer", themeStore.isMobile && "mobile-conn"]}>
        {#if doc.outline && doc.outline.length > 0}
          <div class="drawer-sec">
            <span class="sec-title">Outline</span>
            <div class="toc-list">
              {#each doc.outline as h}
                <button
                  type="button"
                  class="toc-item"
                  style="padding-left: {Math.max(6, (h.level - 1) * 11)}px"
                  onclick={() => {
                    scrollToAnchor(h.anchor);
                    if (themeStore.isMobile) showConnections = false;
                  }}
                >
                  {h.text}
                </button>
              {/each}
            </div>
          </div>
        {/if}

        {#if doc.links && doc.links.length > 0}
          <div class="drawer-sec">
            <span class="sec-title">Links in Document ({doc.links.length})</span>
            <div class="link-chips">
              {#each doc.links.slice(0, 28) as lnk}
                <button
                  type="button"
                  class="ark-btn"
                  style="font-size:11.5px;padding:3px 8px"
                  title="Click to follow · Shift+Click to open in split tile"
                  onclick={(e) => handleDrawerLink(lnk, e)}
                >
                  <ArkIcon
                    name={lnk.kind === "external_url" ? "ui-external-link" : "node-concept"}
                    size={12}
                    {motionTier}
                  />
                  {lnk.label || lnk.target.replace(/_/g, " ")}
                </button>
              {/each}
            </div>
          </div>
        {/if}

        {#if backlinks.length > 0}
          <div class="drawer-sec">
            <span class="sec-title">Vault Backlinks ({backlinks.length})</span>
            {#each backlinks as bl}
              <button
                type="button"
                class="backlink-btn"
                onclick={(e) =>
                  workspaceStore.openDocument(
                    "ark:pkg:user.vault",
                    bl.source_entry_path,
                    bl.source_title,
                    e.shiftKey ? "split" : "current",
                  )}
              >
                <ArkIcon name="src-note" size={13} {motionTier} />
                {bl.source_title}
              </button>
            {/each}
          </div>
        {/if}

        {#if annotations.length > 0}
          <div class="drawer-sec">
            <span class="sec-title">Highlights &amp; Bookmarks ({annotations.length})</span>
            {#each annotations as ann}
              <div class="ann-item">
                <div style="display:flex;justify-content:space-between;align-items:center">
                  <small class="ark-mono" style="text-transform:uppercase">{ann.kind}</small>
                  <button
                    type="button"
                    title="Remove annotation"
                    style="padding:1px 4px;font-size:11px;color:var(--ark-ink-muted)"
                    onclick={() => void removeAnnotation(ann.annotation_id)}
                  >
                    ✕
                  </button>
                </div>
                {#if ann.selected_quote}
                  <p>“{ann.selected_quote}”</p>
                {/if}
              </div>
            {/each}
          </div>
        {/if}
      </aside>
    {/if}
  </div>
</div>

<style>
  .reader-shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    position: relative;
    overflow: hidden;
  }
  .reader-toolbar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 5px 12px;
    border-bottom: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .doc-prov,
  .reader-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .lic-badge {
    font-size: 10.5px;
    padding: 1px 6px;
    border-radius: 4px;
    border: 1px solid var(--ark-line);
  }
  .read-time-pill {
    font-size: 10.5px;
    padding: 1px 6px;
    border-radius: 99px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
    white-space: nowrap;
  }
  .active-sec-crumb {
    font-size: 11.5px;
    color: var(--ark-ink);
    font-weight: 550;
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .scroll-top-btn {
    position: absolute;
    right: 22px;
    bottom: 20px;
    z-index: 36;
    padding: 6px 12px;
    font-size: 12px;
    font-weight: 650;
    background: var(--ark-bg-card);
    color: var(--ark-ink);
    border: 1px solid var(--ark-line-strong);
    border-radius: 99px;
    box-shadow: 0 10px 26px rgba(0, 0, 0, 0.2);
  }
  .scroll-top-btn:hover {
    border-color: var(--ark-accent);
  }
  .active-btn {
    background: color-mix(in srgb, var(--ark-ink) 10%, transparent);
    color: var(--ark-ink);
  }
  .active-bookmark {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
  }
  .lookup-hits {
    display: grid;
    gap: 6px;
    max-height: 230px;
    overflow-y: auto;
  }
  .lookup-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 9px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12.5px;
  }
  .lookup-snip {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    overflow: hidden;
    display: -webkit-box;
    line-clamp: 2;
    -webkit-line-clamp: 2;
    -webkit-box-orient: vertical;
  }
  .typo-wrap {
    position: relative;
  }
  .typo-popover {
    position: absolute;
    right: 0;
    top: calc(100% + 6px);
    width: 230px;
    padding: 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    box-shadow: 0 16px 38px rgba(0, 0, 0, 0.25);
    display: grid;
    gap: 10px;
    z-index: 40;
    color: var(--ark-ink);
  }
  .font-tabs {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 4px;
  }
  .font-tabs button {
    justify-content: center;
    border: 1px solid var(--ark-line);
    font-size: 12px;
  }
  .font-tabs button.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
  }
  .typo-popover label {
    display: grid;
    gap: 3px;
    font-size: 11.5px;
  }
  .reader-body {
    flex: 1;
    display: flex;
    overflow: hidden;
    position: relative;
  }
  .conn-backdrop {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.34);
    z-index: 37;
  }
  .conn-drawer.mobile-conn {
    position: absolute;
    top: 0;
    right: 0;
    bottom: 0;
    z-index: 38;
    width: min(275px, 84vw);
    box-shadow: -14px 0 36px rgba(0, 0, 0, 0.28);
  }
  .prose-stage {
    flex: 1;
    overflow-y: auto;
    padding: 28px clamp(18px, 5vw, 52px) 60px;
    position: relative;
  }
  .prose {
    max-width: var(--ark-reader-measure);
    margin: 0 auto;
    font-family: var(--ark-reader-font);
    font-size: var(--ark-reader-size);
    line-height: 1.68;
  }
  .doc-title {
    font-size: 1.85em;
    line-height: 1.2;
    margin: 0 0 0.7em;
    letter-spacing: -0.02em;
  }
  .doc-html :global(a) {
    color: var(--ark-accent);
    text-decoration: underline;
    text-decoration-color: color-mix(in srgb, var(--ark-accent) 45%, transparent);
    text-underline-offset: 3px;
    font-weight: 600;
    cursor: pointer;
  }
  .doc-html :global(a[data-ark-wiki])::before {
    content: "[[";
    opacity: 0.4;
    font-weight: 400;
    margin-right: 1px;
  }
  .doc-html :global(a[data-ark-wiki])::after {
    content: "]]";
    opacity: 0.4;
    font-weight: 400;
    margin-left: 1px;
  }
  .doc-html :global(a:hover) {
    text-decoration-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 10%, transparent);
    border-radius: 3px;
  }
  .doc-html :global(pre),
  .doc-html :global(code) {
    background: var(--ark-bg-elev);
    border-radius: 5px;
  }
  .doc-html :global(pre) {
    padding: 12px 14px;
    overflow-x: auto;
    border: 1px solid var(--ark-line);
  }
  .doc-html :global(blockquote) {
    margin: 1em 0;
    padding: 4px 14px;
    border-left: 3px solid var(--ark-line-strong);
    color: var(--ark-ink-muted);
  }
  .doc-html :global(img) {
    max-width: 100%;
    border-radius: var(--ark-radius-sm);
  }
  :global(html[data-scheme="dark"])
    .doc-html
    :global([style*="background"]:not(.ark-hl):not(.ark-find-hit)),
  :global(html[data-scheme="dark"]) .doc-html :global([bgcolor]) {
    background-color: var(--ark-bg-elev) !important;
    background-image: none !important;
    color: var(--ark-ink) !important;
    border-color: var(--ark-line-strong) !important;
  }
  :global(html[data-scheme="dark"])
    .doc-html
    :global([style*="color"]:not(.ark-hl):not(.ark-find-hit):not(a)) {
    color: var(--ark-ink) !important;
  }
  .selection-menu {
    position: absolute;
    display: flex;
    align-items: center;
    gap: 3px;
    padding: 4px 6px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.28);
    z-index: 35;
    font-size: 12px;
  }
  .slot-sep {
    width: 1px;
    height: 16px;
    background: var(--ark-line);
    margin: 0 2px;
  }
  .inline-card-creator {
    max-width: var(--ark-reader-measure);
    margin: 0 auto 18px;
    padding: 14px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    display: grid;
    gap: 8px;
  }
  .creator-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .conn-drawer {
    width: 250px;
    border-left: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    padding: 12px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
    flex-shrink: 0;
  }
  .drawer-sec {
    display: grid;
    gap: 6px;
  }
  .sec-title {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.09em;
    text-transform: uppercase;
    color: var(--ark-ink-muted);
  }
  .toc-list {
    display: grid;
    gap: 2px;
  }
  .toc-item {
    width: 100%;
    text-align: left;
    font-size: 12px;
    color: var(--ark-ink-muted);
    padding: 3px 6px;
  }
  .toc-item:hover {
    color: var(--ark-ink);
  }
  .link-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .backlink-btn {
    width: 100%;
    justify-content: flex-start;
    font-size: 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
  }
  .ann-item {
    padding: 7px 9px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
  }
  .ann-item p {
    margin: 3px 0 0;
    color: var(--ark-ink-muted);
  }
  .find-bar {
    position: absolute;
    top: 44px;
    right: 18px;
    z-index: 42;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 8px;
    background: var(--ark-bg-card);
    border: 1.5px solid var(--ark-accent);
    border-radius: var(--ark-radius-sm);
    box-shadow: 0 12px 32px rgba(0, 0, 0, 0.28);
  }
  .find-bar input {
    border: none;
    background: transparent;
    width: 190px;
    padding: 2px 4px;
    font-size: 12.5px;
    outline: none;
  }
  .find-count {
    font-size: 11px;
    color: var(--ark-ink-muted);
    min-width: 44px;
    text-align: center;
  }
  .find-bar button {
    padding: 2px 6px;
    font-size: 12px;
    border-radius: 4px;
  }
  .reading-progress-track {
    height: 2px;
    width: 100%;
    background: transparent;
    flex-shrink: 0;
  }
  .reading-progress-fill {
    height: 100%;
    background: var(--ark-accent);
    transition: width 0.12s ease;
  }
  .doc-html :global(mark.ark-saved-highlight) {
    background: color-mix(in srgb, var(--ark-warn) 30%, transparent);
    color: inherit;
    padding: 1px 2px;
    border-radius: 3px;
    border-bottom: 1.5px solid var(--ark-warn);
  }
  .doc-html :global(mark.ark-find-hit) {
    background: color-mix(in srgb, var(--ark-warn) 42%, transparent);
    color: inherit;
    padding: 0 2px;
    border-radius: 3px;
  }
  .doc-html :global(mark.ark-find-hit.active) {
    background: var(--ark-warn);
    color: #111;
    outline: 2px solid var(--ark-accent);
  }
  .toast {
    position: absolute;
    bottom: 14px;
    right: 16px;
    padding: 7px 13px;
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
    font-weight: 600;
    z-index: 45;
  }
  .err-box {
    color: var(--ark-danger);
    padding: 16px;
  }
  @media (max-width: 780px) {
    .conn-drawer:not(.mobile-conn) {
      position: absolute;
      top: 0;
      right: 0;
      bottom: 0;
      z-index: 38;
      width: min(275px, 84vw);
      box-shadow: -14px 0 36px rgba(0, 0, 0, 0.28);
    }
    .find-bar {
      left: 10px;
      right: 10px;
    }
    .find-bar input {
      flex: 1;
      width: auto;
      min-width: 0;
    }
    .selection-menu {
      max-width: calc(100% - 16px);
      flex-wrap: wrap;
    }
  }
</style>
