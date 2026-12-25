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
  let searchMode = $state<SearchMode>("hybrid");
  let results = $state<FusedSearchResult[]>([]);
  let selectedPkgId = $state<string>("");
  let entries = $state<EntrySummary[]>([]);

  let showMountBar = $state(false);
  let mountId = $state("local.archive");
  let mountPath = $state("");
  let busyMsg = $state<string | null>(null);

  function iconForFormat(fmt: string): string {
    if (fmt === "zim") return "src-wiki";
    if (fmt === "pdf") return "src-pdf";
    if (fmt === "epub") return "src-book";
    return "src-note";
  }

  function fmtBytes(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.max(1, Math.round(b / 1024))} KiB`;
  }

  async function runSearch() {
    if (!query.trim()) {
      results = [];
      return;
    }
    try {
      results = await invoke<FusedSearchResult[]>("search_knowledge", {
        queryText: query.trim(),
        mode: searchMode,
        packageFilter: selectedPkgId ? [selectedPkgId] : null,
        limit: 30,
      });
    } catch (err) {
      busyMsg = String(err);
    }
  }

  async function browsePackage(pkgId: string) {
    selectedPkgId = selectedPkgId === pkgId ? "" : pkgId;
    if (!selectedPkgId) {
      entries = [];
      return;
    }
    try {
      entries = await invoke<EntrySummary[]>("list_package_entries", {
        packageId: selectedPkgId,
        offset: 0,
        limit: 80,
      });
    } catch {
      entries = [];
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
      await browsePackage(id.startsWith("ark:pkg:") ? id : `ark:pkg:${id}`);
    } catch (err) {
      busyMsg = String(err);
    }
  }

  $effect(() => {
    if (!selectedPkgId && packages.length > 0) {
      void browsePackage(packages[0].id);
    }
  });
</script>

<div class="lib-layout">
  <aside class="pkg-col">
    <div class="col-head">
      <strong>Mounted Archives</strong>
      <button
        type="button"
        class="ark-btn"
        title="Mount local .zim, .epub, .pdf, or Markdown folder"
        onclick={() => (showMountBar = !showMountBar)}
      >
        <ArkIcon name="act-import" size={14} {motionTier} />
        Mount
      </button>
    </div>

    {#if showMountBar}
      <div class="mount-box">
        <input bind:value={mountId} placeholder="Package ID (e.g. wiki.local)" />
        <input bind:value={mountPath} placeholder="Path to .zim / .epub / .pdf / folder" />
        <button type="button" class="ark-btn-primary" onclick={mountLocalArchive}>
          Mount &amp; Index
        </button>
      </div>
    {/if}

    <div class="pkg-list">
      {#each packages as pkg}
        <button
          type="button"
          class={["pkg-item", selectedPkgId === pkg.id && "active"]}
          onclick={() => browsePackage(pkg.id)}
        >
          <ArkIcon name={iconForFormat(pkg.format)} size={18} {motionTier} />
          <div class="pkg-meta">
            <strong>{pkg.display_name}</strong>
            <span>{pkg.format.toUpperCase()} · {fmtBytes(pkg.archive_bytes)}</span>
          </div>
        </button>
      {:else}
        <p class="muted">No archives mounted yet. Click Mount or install from Packages.</p>
      {/each}
    </div>
  </aside>

  <section class="content-col">
    <div class="search-row">
      <div class="search-box">
        <ArkIcon name="act-search" size={16} {motionTier} />
        <input
          bind:value={query}
          oninput={runSearch}
          onkeydown={(e) => e.key === "Enter" && runSearch()}
          placeholder="Full-text search across titles, headings, and document bodies (RU / EN)…"
        />
      </div>
      <select bind:value={searchMode} onchange={runSearch}>
        <option value="hybrid">Hybrid (BM25 + Fuzzy)</option>
        <option value="lexical">Lexical (BM25)</option>
        <option value="exact">Exact Phrase</option>
      </select>
    </div>

    {#if busyMsg}
      <div class="notice">{busyMsg}</div>
    {/if}

    {#if query.trim()}
      <div class="list-head">
        <span>Search Results ({results.length})</span>
        <small>Click to read · Shift+Click to open in split tile</small>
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
                  size={16}
                  {motionTier}
                />
                {hit.title}
              </button>
              <div class="hit-actions">
                <span class="ark-mono">{hit.package_id.replace("ark:pkg:", "")}</span>
                <button
                  type="button"
                  title="Open side-by-side in split tile"
                  onclick={() =>
                    workspaceStore.openDocument(hit.package_id, hit.entry_path, hit.title, "split")}
                >
                  <ArkIcon name="ui-sidebar" size={14} {motionTier} />
                </button>
              </div>
            </div>
            <p class="snippet">{@html hit.snippet}</p>
          </div>
        {:else}
          <p class="muted">No matching documents found.</p>
        {/each}
      </div>
    {:else}
      <div class="list-head">
        <span>
          {selectedPkgId ? `Directory · ${selectedPkgId.replace("ark:pkg:", "")}` : "Select an archive"}
        </span>
        <small>{entries.length} entries listed</small>
      </div>
      <div class="entry-grid">
        {#each entries.filter((e) => !e.is_redirect) as ent}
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
            <ArkIcon name="src-book" size={15} {motionTier} />
            <span class="entry-title">{ent.title || ent.entry_path}</span>
            <span class="entry-path ark-mono">{ent.entry_path}</span>
          </button>
        {/each}
      </div>
    {/if}
  </section>
</div>

<style>
  .lib-layout {
    height: 100%;
    display: grid;
    grid-template-columns: 250px 1fr;
    overflow: hidden;
  }
  .pkg-col {
    border-right: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow-y: auto;
  }
  .col-head,
  .list-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .list-head {
    font-size: 12px;
    color: var(--ark-ink-muted);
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
    background: color-mix(in srgb, var(--ark-accent) 10%, var(--ark-bg-card));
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
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .content-col {
    padding: 14px 18px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .search-row {
    display: flex;
    gap: 8px;
  }
  .search-box {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 8px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 0 10px;
  }
  .search-box input {
    flex: 1;
    border: 0;
    background: transparent;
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
    gap: 7px;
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
  .entry-row {
    width: 100%;
    justify-content: flex-start;
    padding: 8px 11px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    text-align: left;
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
      max-height: 190px;
      border-right: 0;
      border-bottom: 1px solid var(--ark-line);
    }
  }
</style>
