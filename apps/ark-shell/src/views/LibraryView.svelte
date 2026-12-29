<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    EntrySummary,
    FusedSearchResult,
    InstalledPackageRecord,
    MotionTier,
    SearchMode,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    packages: InstalledPackageRecord[];
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { packages, motionTier, onRefreshEngine }: Props = $props();

  let query = $state("");
  let dirFilter = $state("");
  let searchMode = $state<SearchMode>("hybrid");
  let sourceScope = $state<"all" | "notes" | "archives">("all");
  let results = $state<FusedSearchResult[]>([]);
  let selectedPkgId = $state<string>("");
  let entries = $state<EntrySummary[]>([]);
  let entryOffset = $state(0);
  let hasMoreEntries = $state(false);
  const PAGE_SIZE = 80;

  let showMountBar = $state(false);
  let mountId = $state("local.archive");
  let mountPath = $state("");
  let busyMsg = $state<string | null>(null);

  const visiblePackages = $derived(
    packages.filter((p) => {
      if (sourceScope === "notes") return p.id === "ark:pkg:user.vault";
      if (sourceScope === "archives") return p.id !== "ark:pkg:user.vault";
      return true;
    }),
  );

  const filteredEntries = $derived.by(() => {
    const clean = entries.filter((e) => !e.is_redirect);
    const needle = dirFilter.trim().toLowerCase();
    if (!needle) return clean;
    return clean.filter(
      (e) =>
        (e.title || "").toLowerCase().includes(needle) ||
        e.entry_path.toLowerCase().includes(needle),
    );
  });

  function iconForFormat(fmt: string): string {
    if (fmt === "zim") return "src-wiki";
    if (fmt === "pdf") return "src-pdf";
    if (fmt === "epub") return "src-book";
    if (fmt === "pmtiles") return "map-layers";
    return "src-note";
  }

  function fmtBytes(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.max(1, Math.round(b / 1024))} KiB`;
  }

  function computePackageFilter(): string[] | null {
    if (selectedPkgId) return [selectedPkgId];
    if (sourceScope === "notes") return ["ark:pkg:user.vault"];
    if (sourceScope === "archives") {
      const ids = packages.filter((p) => p.id !== "ark:pkg:user.vault").map((p) => p.id);
      return ids.length > 0 ? ids : null;
    }
    return null;
  }

  async function runSearch() {
    if (!query.trim()) {
      results = [];
      return;
    }
    try {
      results = await invoke<FusedSearchResult[]>("search_knowledge", {
        text: query.trim(),
        mode: searchMode,
        packageFilter: computePackageFilter(),
        limit: 40,
      });
    } catch (err) {
      busyMsg = String(err);
    }
  }

  async function loadEntries(pkgId: string, reset = true) {
    const nextOffset = reset ? 0 : entryOffset;
    try {
      const batch = await invoke<EntrySummary[]>("list_package_entries", {
        packageId: pkgId,
        offset: nextOffset,
        limit: PAGE_SIZE,
      });
      entries = reset ? batch : [...entries, ...batch];
      entryOffset = nextOffset + batch.length;
      hasMoreEntries = batch.length === PAGE_SIZE;
    } catch {
      if (reset) entries = [];
      hasMoreEntries = false;
    }
  }

  async function selectSource(pkgId: string) {
    selectedPkgId = selectedPkgId === pkgId ? "" : pkgId;
    dirFilter = "";
    if (!selectedPkgId) {
      entries = [];
      hasMoreEntries = false;
    } else {
      await loadEntries(selectedPkgId, true);
    }
    if (query.trim()) {
      void runSearch();
    }
  }

  async function mountLocalArchive() {
    if (!mountId.trim() || !mountPath.trim()) return;
    busyMsg = "Mounting & indexing archive zero-copy…";
    try {
      const id = mountId.trim();
      await invoke("mount_local_package", { packageId: id, path: mountPath.trim() });
      await invoke("index_mounted_package", { packageId: id, batchSize: 300 });
      await onRefreshEngine();
      showMountBar = false;
      mountPath = "";
      busyMsg = null;
      const fullId = id.startsWith("ark:pkg:") ? id : `ark:pkg:${id}`;
      selectedPkgId = fullId;
      await loadEntries(fullId, true);
    } catch (err) {
      busyMsg = String(err);
    }
  }

  $effect(() => {
    if (!selectedPkgId && packages.length > 0 && !query.trim()) {
      const firstId = packages[0].id;
      selectedPkgId = firstId;
      void loadEntries(firstId, true);
    }
  });
</script>

<div class="lib-layout">
  <aside class="pkg-col">
    <div class="col-head">
      <div>
        <strong>Sources ({packages.length})</strong>
        <div class="col-sub">Notes, books &amp; wikis</div>
      </div>
      <button
        type="button"
        class="ark-btn"
        style="padding:4px 8px;font-size:11.5px"
        title="Add a local .zim, .epub, .pdf, or Markdown folder"
        onclick={() => (showMountBar = !showMountBar)}
      >
        <ArkIcon name="ui-plus" size={13} {motionTier} />
        Add File
      </button>
    </div>

    <div class="scope-pills">
      {#each [
        { id: "all", label: "All" },
        { id: "notes", label: "Notes" },
        { id: "archives", label: "Archives" },
      ] as sc}
        <button
          type="button"
          class={["scope-btn", sourceScope === sc.id && "active"]}
          onclick={() => {
            sourceScope = sc.id as typeof sourceScope;
            if (query.trim()) void runSearch();
          }}
        >
          {sc.label}
        </button>
      {/each}
    </div>

    {#if showMountBar}
      <div class="mount-box">
        <input bind:value={mountId} placeholder="Short ID (e.g. physics.book)" />
        <input bind:value={mountPath} placeholder="Full path to .zim / .epub / .pdf / folder" />
        <button type="button" class="ark-btn-primary" onclick={mountLocalArchive}>
          Mount &amp; Index
        </button>
      </div>
    {/if}

    <div class="pkg-list">
      {#each visiblePackages as pkg}
        <button
          type="button"
          class={["pkg-item", selectedPkgId === pkg.id && "active"]}
          onclick={() => selectSource(pkg.id)}
        >
          <ArkIcon name={iconForFormat(pkg.format)} size={17} {motionTier} />
          <div class="pkg-meta">
            <strong>{pkg.display_name}</strong>
            <span>{pkg.format.toUpperCase()} · {fmtBytes(pkg.archive_bytes)}</span>
          </div>
        </button>
      {:else}
        <p class="muted">No sources match this filter.</p>
      {/each}
    </div>

    <button
      type="button"
      class="catalog-cta"
      onclick={() => workspaceStore.openView("packages")}
    >
      <ArkIcon name="act-download" size={14} {motionTier} />
      Download More Wikis &amp; Maps →
    </button>
  </aside>

  <section class="content-col">
    <header class="lib-header">
      <div>
        <h2>Unified Library</h2>
        <p>Search across your personal notes and gigabytes of offline books or Wikipedia articles in milliseconds.</p>
      </div>
    </header>

    <div class="search-row">
      <div class="search-box">
        <ArkIcon name="act-search" size={16} {motionTier} />
        <input
          bind:value={query}
          oninput={runSearch}
          onkeydown={(e) => e.key === "Enter" && runSearch()}
          placeholder="Search inside titles & full text of {selectedPkgId ? 'selected source' : 'all sources'}…"
        />
        {#if query}
          <button
            type="button"
            class="clear-x"
            title="Clear search"
            onclick={() => {
              query = "";
              results = [];
            }}
          >
            ✕
          </button>
        {/if}
      </div>
      <select bind:value={searchMode} onchange={runSearch}>
        <option value="hybrid">Smart Search (Hybrid)</option>
        <option value="lexical">Exact Words (BM25)</option>
        <option value="exact">Exact Phrase</option>
      </select>
    </div>

    {#if busyMsg}
      <div class="notice">{busyMsg}</div>
    {/if}

    {#if query.trim()}
      <div class="list-head">
        <span>Found <b>{results.length}</b> matching document(s)</span>
        <small>Click to read · Shift+Click to open side-by-side</small>
      </div>
      <div class="hit-list">
        {#each results as hit}
          <div class="hit-card">
            <div class="hit-top">
              <button
                type="button"
                class="hit-title"
                onclick={(e) =>
                  workspaceStore.openDocument(
                    hit.package_id,
                    hit.entry_path,
                    hit.title,
                    e.shiftKey ? "split" : "current",
                  )}
              >
                <ArkIcon
                  name={hit.package_id.includes("vault") ? "src-note" : "src-wiki"}
                  size={15}
                  {motionTier}
                />
                {hit.title}
              </button>
              <div class="hit-actions">
                <span class="src-badge ark-mono">
                  {hit.package_id === "ark:pkg:user.vault"
                    ? "My Note"
                    : hit.package_id.replace("ark:pkg:", "")}
                </span>
                <button
                  type="button"
                  title="Open side-by-side in split tile"
                  onclick={() =>
                    workspaceStore.openDocument(
                      hit.package_id,
                      hit.entry_path,
                      hit.title,
                      "split",
                    )}
                >
                  <ArkIcon name="ui-sidebar" size={14} {motionTier} />
                </button>
              </div>
            </div>
            <p class="snippet">{@html hit.snippet}</p>
          </div>
        {:else}
          <div class="empty-box">
            No matching documents found for “{query}”. Try switching to <b>Smart Search</b> or clearing the source filter.
          </div>
        {/each}
      </div>
    {:else if selectedPkgId}
      <div class="dir-bar">
        <div class="list-head">
          <span>
            Browsing <b>{packages.find((p) => p.id === selectedPkgId)?.display_name ?? selectedPkgId}</b>
            ({filteredEntries.length} shown)
          </span>
        </div>
        <input
          bind:value={dirFilter}
          placeholder="Filter titles in this list…"
          style="width:220px;font-size:12px"
        />
      </div>

      <div class="entry-grid">
        {#each filteredEntries as ent}
          <div class="entry-row-wrap">
            <button
              type="button"
              class="entry-row"
              onclick={(e) =>
                workspaceStore.openDocument(
                  selectedPkgId,
                  ent.entry_path,
                  ent.title,
                  e.shiftKey ? "split" : "current",
                )}
            >
              <ArkIcon
                name={selectedPkgId === "ark:pkg:user.vault" ? "src-note" : "src-book"}
                size={15}
                {motionTier}
              />
              <span class="entry-title">{ent.title || ent.entry_path}</span>
              <span class="entry-path ark-mono">{ent.entry_path}</span>
            </button>
            <button
              type="button"
              class="split-open-btn"
              title="Open in side-by-side split pane"
              onclick={() =>
                workspaceStore.openDocument(selectedPkgId, ent.entry_path, ent.title, "split")}
            >
              <ArkIcon name="ui-sidebar" size={13} {motionTier} />
            </button>
          </div>
        {:else}
          <div class="empty-box">
            No articles found in this source.
          </div>
        {/each}
      </div>

      {#if hasMoreEntries}
        <button
          type="button"
          class="ark-btn"
          style="justify-content:center"
          onclick={() => loadEntries(selectedPkgId, false)}
        >
          Load More Entries…
        </button>
      {/if}
    {:else}
      <div class="empty-box">
        Pick a source on the left to browse its articles, or type above to search everything at once.
      </div>
    {/if}
  </section>
</div>

<style>
  .lib-layout {
    height: 100%;
    display: grid;
    grid-template-columns: 268px 1fr;
    overflow: hidden;
  }
  .pkg-col {
    border-right: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 9px;
    overflow-y: auto;
  }
  .col-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 6px;
  }
  .col-sub {
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .scope-pills {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 2px;
    padding: 2px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .scope-btn {
    justify-content: center;
    padding: 4px;
    font-size: 11.5px;
    border-radius: 5px;
    color: var(--ark-ink-muted);
  }
  .scope-btn.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .mount-box {
    display: grid;
    gap: 6px;
    padding: 9px;
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-card);
  }
  .pkg-list {
    display: grid;
    gap: 5px;
    flex: 1;
    align-content: start;
  }
  .pkg-item {
    width: 100%;
    text-align: left;
    padding: 8px 10px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    border-radius: var(--ark-radius-sm);
  }
  .pkg-item.active {
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 11%, var(--ark-bg-card));
  }
  .pkg-meta {
    display: grid;
    min-width: 0;
  }
  .pkg-meta strong {
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pkg-meta span {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
  }
  .catalog-cta {
    width: 100%;
    justify-content: center;
    padding: 8px 10px;
    font-size: 12px;
    font-weight: 600;
    border: 1px dashed var(--ark-line-strong);
    background: var(--ark-bg-card);
    border-radius: var(--ark-radius-sm);
    margin-top: auto;
  }
  .content-col {
    padding: 16px 20px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .lib-header h2 {
    margin: 0;
    font-size: 18px;
    letter-spacing: -0.01em;
  }
  .lib-header p {
    margin: 3px 0 0;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
  }
  .search-row {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .search-box {
    flex: 1;
    min-width: 240px;
    display: flex;
    align-items: center;
    gap: 8px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    padding: 0 10px;
  }
  .search-box input {
    flex: 1;
    border: 0;
    background: transparent;
  }
  .clear-x {
    font-size: 11px;
    color: var(--ark-ink-muted);
    padding: 2px 5px;
  }
  .dir-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .list-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 12px;
    color: var(--ark-ink-muted);
    gap: 10px;
  }
  .list-head b {
    color: var(--ark-ink);
  }
  .notice {
    padding: 8px 12px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    font-size: 12.5px;
  }
  .hit-list,
  .entry-grid {
    display: grid;
    gap: 6px;
  }
  .hit-card {
    padding: 11px 13px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
  }
  .hit-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .hit-title {
    font-weight: 650;
    font-size: 14px;
    padding: 2px 4px;
    text-align: left;
  }
  .hit-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .src-badge {
    font-size: 10.5px;
    padding: 2px 7px;
    border-radius: 99px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
  }
  .snippet {
    margin: 5px 0 0;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
  }
  .snippet :global(b) {
    color: var(--ark-ink);
    background: color-mix(in srgb, var(--ark-accent) 18%, transparent);
    padding: 0 2px;
    border-radius: 3px;
  }
  .entry-row-wrap {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .entry-row {
    flex: 1;
    min-width: 0;
    justify-content: flex-start;
    padding: 8px 11px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    text-align: left;
  }
  .entry-row:hover {
    border-color: var(--ark-line-strong);
  }
  .entry-title {
    flex: 1;
    font-weight: 550;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .entry-path {
    font-size: 11px;
    color: var(--ark-ink-muted);
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .split-open-btn {
    padding: 8px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    border-radius: var(--ark-radius-sm);
    color: var(--ark-ink-muted);
  }
  .empty-box {
    padding: 20px;
    text-align: center;
    border: 1px dashed var(--ark-line-strong);
    border-radius: var(--ark-radius);
    color: var(--ark-ink-muted);
    font-size: 12.5px;
  }
  .muted {
    color: var(--ark-ink-muted);
    font-size: 12.5px;
  }
  @media (max-width: 720px) {
    .lib-layout {
      grid-template-columns: 1fr;
    }
    .pkg-col {
      max-height: 210px;
      border-right: 0;
      border-bottom: 1px solid var(--ark-line);
    }
  }
</style>
