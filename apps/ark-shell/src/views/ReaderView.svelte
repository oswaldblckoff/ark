<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    AnnotationRecord,
    BacklinkRecord,
    EntrySummary,
    ExtractedDocLink,
    MotionTier,
    NormalizedDocument,
    ReaderFontFamily,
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
  let toast = $state<string | null>(null);

  // Floating text-selection menu state
  let selectionQuote = $state("");
  let menuPos = $state<{ x: number; y: number } | null>(null);
  let showCardModal = $state(false);
  let cardFront = $state("");
  let cardBack = $state("");

  let articleEl = $state<HTMLElement | null>(null);

  function notify(msg: string) {
    toast = msg;
    setTimeout(() => {
      if (toast === msg) toast = null;
    }, 2400);
  }

  async function loadCurrentDocument(pkgId: string, entryPath: string) {
    loadError = null;
    try {
      const loaded = await invoke<NormalizedDocument>("open_package_document", {
        packageId: pkgId,
        entryPath,
      });
      doc = loaded;
      workspaceStore.updateTabTitle(tab.id, loaded.title);

      annotations = await invoke<AnnotationRecord[]>("list_document_annotations", {
        packageId: loaded.package_id,
        entryPath: loaded.entry_path,
      });
      backlinks = await invoke<BacklinkRecord[]>("get_vault_backlinks", {
        targetRef: loaded.title,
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

      <button type="button" title="Bookmark Article" onclick={() => addHighlight("bookmark")}>
        <ArkIcon name="act-bookmark" size={15} {motionTier} />
      </button>

      {#if doc}
        <button
          type="button"
          title="Jump to Knowledge Graph"
          onclick={() => workspaceStore.openView("atlas", { initialQuery: doc!.title, inSplit: "row" })}
        >
          <ArkIcon name="act-graph-jump" size={15} {motionTier} />
        </button>
      {/if}

      <div class="typo-wrap">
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
        class={[showConnections && "active-btn"]}
        title="Toggle Outline & Knowledge Connections"
        onclick={() => (showConnections = !showConnections)}
      >
        <ArkIcon name="act-toc" size={15} {motionTier} />
      </button>
    </div>
  </div>

  {#if toast}
    <div class="toast">{toast}</div>
  {/if}

  <div class="reader-body">
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <article
      bind:this={articleEl}
      class="prose-stage"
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
            class="future-slot"
            title="Offline Translator plugin slot (v1.1 module)"
            onclick={() => notify("Offline Translator module slot ready for v1.1 plugin")}
          >
            Translate
          </button>
          <button
            type="button"
            class="future-slot"
            title="Offline TTS Voice Reader slot (v1.1 module)"
            onclick={() => notify("Offline Voice TTS module slot ready for v1.1 plugin")}
          >
            Speak
          </button>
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

    {#if showConnections && doc}
      <aside class="conn-drawer">
        {#if doc.outline && doc.outline.length > 0}
          <div class="drawer-sec">
            <span class="sec-title">Outline</span>
            <div class="toc-list">
              {#each doc.outline as h}
                <button
                  type="button"
                  class="toc-item"
                  style="padding-left: {Math.max(6, (h.level - 1) * 11)}px"
                  onclick={() => scrollToAnchor(h.anchor)}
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
                <small class="ark-mono" style="text-transform:uppercase">{ann.kind}</small>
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
  .active-btn {
    background: color-mix(in srgb, var(--ark-ink) 10%, transparent);
    color: var(--ark-ink);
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
  .future-slot {
    font-size: 11px;
    color: var(--ark-ink-muted);
    opacity: 0.75;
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
    .conn-drawer {
      display: none;
    }
  }
</style>
