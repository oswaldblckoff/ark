<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    AnnotationRecord,
    EngineSnapshot,
    MotionTier,
    RandomArticleHit,
    ReadingProgressRecord,
    SavedNoteSummary,
    ViewKind,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    snapshot: EngineSnapshot | null;
    notes: SavedNoteSummary[];
    motionTier: MotionTier;
    onOpenOmnibar: () => void;
    onOpenQuickCapture?: () => void;
  }

  let { snapshot, notes, motionTier, onOpenOmnibar, onOpenQuickCapture }: Props = $props();

  let bookmarks = $state<AnnotationRecord[]>([]);
  let recentReading = $state<ReadingProgressRecord[]>([]);

  async function openRandomDiscovery() {
    try {
      const hit = await invoke<RandomArticleHit>("pick_random_article_cmd", {
        packageId: null,
      });
      workspaceStore.openDocument(hit.package_id, hit.entry_path, hit.title, "current");
    } catch {}
  }

  $effect(() => {
    void invoke<AnnotationRecord[]>("list_all_annotations_cmd", {
      kind: "bookmark",
      limit: 6,
    })
      .then((res) => (bookmarks = res))
      .catch(() => {});

    void invoke<ReadingProgressRecord[]>("list_recent_reading_progress_cmd", {
      limit: 4,
    })
      .then((res) => (recentReading = res))
      .catch(() => {});
  });

  interface HubGroup {
    title: string;
    subtitle: string;
    tiles: { kind: ViewKind; title: string; sub: string; icon: string }[];
  }

  const HUB_GROUPS: HubGroup[] = [
    {
      title: "Knowledge",
      subtitle: "Read, write, and connect everything in one place",
      tiles: [
        {
          kind: "library",
          title: "Library & Graph",
          sub: "Search all docs, books & interactive Knowledge Graph",
          icon: "nav-library",
        },
        {
          kind: "vault",
          title: "Vault & Folders",
          sub: "Nested Markdown notes, backlinks & web clips",
          icon: "nav-vault",
        },
        {
          kind: "atlas",
          title: "Offline Maps",
          sub: "Standalone PMTiles vector maps & geo pins",
          icon: "map-layers",
        },
      ],
    },
    {
      title: "Study & Tools",
      subtitle: "Active learning and offline utilities",
      tiles: [
        {
          kind: "learn",
          title: "ARK Learn",
          sub: "Spaced-repetition flashcards & courses",
          icon: "nav-learn",
        },
        {
          kind: "toolbox",
          title: "Mini-Apps Toolbox",
          sub: "Calculator, unit converter, crypto & reference",
          icon: "nav-toolbox",
        },
      ],
    },
    {
      title: "System & Sync",
      subtitle: "Get archives, transfer to devices, and pick your storage folder",
      tiles: [
        {
          kind: "packages",
          title: "Catalog & Downloads",
          sub: "Download Wikipedia, docs & offline maps",
          icon: "nav-packages",
        },
        {
          kind: "porter",
          title: "ARK Porter",
          sub: "Step-by-step transfer to USB, Phone, or ESP32",
          icon: "nav-porter",
        },
        {
          kind: "settings",
          title: "Settings & Storage",
          sub: "External data folder, themes & reading style",
          icon: "nav-settings",
        },
      ],
    },
  ];

  function launch(e: MouseEvent, kind: ViewKind) {
    if (e.shiftKey) {
      workspaceStore.openView(kind, { inSplit: "row" });
    } else if (e.ctrlKey || e.metaKey) {
      workspaceStore.openView(kind, { inNewTab: true });
    } else {
      workspaceStore.openView(kind);
    }
  }
</script>

<div class="bridge">
  <div class="bridge-inner">
    <div class="hero">
      <div class="hero-mark">
        <ArkIcon name="logo-mark" size={42} {motionTier} />
      </div>
      <h1>ARK</h1>
      <p class="tagline">Preserve. Connect. Explore.</p>
    </div>

    <button type="button" class="hero-search" onclick={onOpenOmnibar}>
      <ArkIcon name="act-search" size={18} {motionTier} />
      <span>Search your notes &amp; archives, calculate, or run commands…</span>
      {#if !themeStore.isMobile}
        <kbd>{themeStore.config.shortcuts.omnibar.replace(/\+/g, " ")}</kbd>
      {/if}
    </button>

    <div class="quick-actions-row">
      {#if onOpenQuickCapture}
        <button
          type="button"
          class="ark-btn-primary"
          title="Quick Capture ({themeStore.config.shortcuts.quickCapture})"
          onclick={onOpenQuickCapture}
        >
          <ArkIcon name="ui-plus" size={14} {motionTier} />
          Quick Capture
        </button>
      {/if}
      <button
        type="button"
        class={onOpenQuickCapture ? "ark-btn" : "ark-btn-primary"}
        onclick={() => workspaceStore.openView("vault")}
      >
        <ArkIcon name="nav-vault" size={14} {motionTier} />
        Vault Studio
      </button>
      <button
        type="button"
        class="ark-btn"
        onclick={() => workspaceStore.openView("learn")}
      >
        <ArkIcon name="learn-cards-horizontal" size={14} {motionTier} />
        Review Flashcards {snapshot && snapshot.flashcard_due_count > 0 ? `(${snapshot.flashcard_due_count} due)` : ""}
      </button>
      <button
        type="button"
        class="ark-btn"
        onclick={() => workspaceStore.openView("packages")}
      >
        <ArkIcon name="act-download" size={14} {motionTier} />
        Download Archives
      </button>
      <button
        type="button"
        class="ark-btn"
        title="Open a random article from your offline library"
        onclick={() => void openRandomDiscovery()}
      >
        <ArkIcon name="src-wiki" size={14} {motionTier} />
        Random Article
      </button>
      <button
        type="button"
        class="ark-btn"
        onclick={() => workspaceStore.openView("library", { subTab: "graph" })}
      >
        <ArkIcon name="nav-atlas" size={14} {motionTier} />
        Knowledge Graph
      </button>
    </div>

    {#if workspaceStore.pendingSession}
      <div class="session-banner">
        <div class="session-info">
          <ArkIcon name="ui-refresh" size={18} {motionTier} />
          <div>
            <strong>Restore Previous Session ({workspaceStore.pendingSession.tileCount} tiles)</strong>
            <div class="session-titles">
              {workspaceStore.pendingSession.tabTitles.join(" · ")}
            </div>
          </div>
        </div>
        <div class="session-actions">
          <button
            type="button"
            class="ark-btn-primary"
            onclick={() => workspaceStore.restorePendingSession()}
          >
            Restore Workspace
          </button>
          <button
            type="button"
            title="Dismiss"
            onclick={() => workspaceStore.dismissPendingSession()}
          >
            <ArkIcon name="ui-close" size={15} {motionTier} />
          </button>
        </div>
      </div>
    {/if}

    {#if snapshot}
      <div class="status-strip">
        <button type="button" class="pill" onclick={() => workspaceStore.openView("library")}>
          <ArkIcon name="src-wiki" size={14} {motionTier} />
          <b>{snapshot.catalog_document_count}</b> indexed items
        </button>
        <button
          type="button"
          class="pill"
          onclick={() => workspaceStore.openView("library", { subTab: "graph" })}
        >
          <ArkIcon name="node-concept" size={14} {motionTier} />
          <b>{snapshot.graph_node_count}</b> graph nodes
        </button>
        <button type="button" class="pill" onclick={() => workspaceStore.openView("learn")}>
          <ArkIcon name="learn-cards-horizontal" size={14} {motionTier} />
          <b>{snapshot.flashcard_due_count}</b> due cards
        </button>
        {#if snapshot.data_root_path}
          <button
            type="button"
            class="pill"
            title={snapshot.data_root_path}
            onclick={() => workspaceStore.openView("settings")}
          >
            <ArkIcon name="res-disk" size={14} {motionTier} />
            Folder: <b class="folder-name">{snapshot.data_root_path.split(/[\\/]/).filter(Boolean).pop() || "ark-data"}</b>
          </button>
        {/if}
      </div>
    {/if}

    <div class="groups-stack">
      {#each HUB_GROUPS as group}
        <section class="hub-group">
          <div class="group-head">
            <span class="section-cap">{group.title}</span>
            <span class="group-sub">{group.subtitle}</span>
          </div>
          <div class="module-grid">
            {#each group.tiles as tile}
              <button
                type="button"
                class="module-card"
                title="Click to open · Shift+Click to split side-by-side"
                onclick={(e) => launch(e, tile.kind)}
              >
                <span class="mod-icon">
                  <ArkIcon name={tile.icon} size={21} {motionTier} />
                </span>
                <div class="mod-copy">
                  <strong>{tile.title}</strong>
                  <span>{tile.sub}</span>
                </div>
              </button>
            {/each}
          </div>
        </section>
      {/each}
    </div>

    {#if recentReading.length > 0}
      <div class="recent-notes">
        <span class="section-cap">Continue Reading</span>
        <div class="reading-grid">
          {#each recentReading as rp (`${rp.package_id}|${rp.entry_path}`)}
            <button
              type="button"
              class="reading-card"
              onclick={(e) =>
                workspaceStore.openDocument(
                  rp.package_id,
                  rp.entry_path,
                  rp.title,
                  !themeStore.isMobile && e.shiftKey ? "split" : "current",
                )}
            >
              <div class="rc-top">
                <ArkIcon
                  name={rp.package_id === "ark:pkg:user.vault" ? "src-note" : "src-book"}
                  size={15}
                  {motionTier}
                />
                <strong>{rp.title}</strong>
                <span class="rc-pct ark-mono">{Math.max(1, Math.round(rp.scroll_ratio * 100))}%</span>
              </div>
              <div class="rc-track">
                <div
                  class="rc-fill"
                  style="width: {Math.max(3, Math.round(rp.scroll_ratio * 100))}%"
                ></div>
              </div>
            </button>
          {/each}
        </div>
      </div>
    {/if}

    {#if bookmarks.length > 0}
      <div class="recent-notes">
        <span class="section-cap">Pinned Bookmarks</span>
        <div class="note-chips">
          {#each bookmarks as bm (bm.annotation_id)}
            <button
              type="button"
              class="ark-btn"
              onclick={(e) =>
                workspaceStore.openDocument(
                  bm.package_id,
                  bm.entry_path,
                  bm.entry_path.split("/").pop()?.replace(/\.md$/i, ""),
                  e.shiftKey ? "split" : "current",
                )}
            >
              <ArkIcon name="act-bookmark" size={13} {motionTier} />
              {bm.entry_path.split("/").pop()?.replace(/\.md$/i, "").replace(/_/g, " ") || bm.entry_path}
            </button>
          {/each}
        </div>
      </div>
    {/if}

    {#if notes.length > 0}
      <div class="recent-notes">
        <span class="section-cap">Recent Notes</span>
        <div class="note-chips">
          {#each notes.slice(0, 5) as n}
            <button
              type="button"
              class="ark-btn"
              onclick={(e) =>
                workspaceStore.openDocument(
                  "ark:pkg:user.vault",
                  n.entry_path,
                  n.title,
                  e.shiftKey ? "split" : "current",
                )}
            >
              <ArkIcon
                name={n.kind === "clip" ? "src-webclip" : "src-note"}
                size={14}
                {motionTier}
              />
              {n.title}
            </button>
          {/each}
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  .bridge {
    height: 100%;
    overflow-y: auto;
    display: grid;
    justify-items: center;
    padding: 26px 20px 42px;
  }
  .bridge-inner {
    width: min(820px, 100%);
    display: grid;
    gap: 18px;
    align-content: start;
  }
  .hero {
    text-align: center;
    display: grid;
    justify-items: center;
    gap: 4px;
  }
  .hero-mark {
    width: 60px;
    height: 60px;
    border-radius: calc(var(--ark-radius) + 4px);
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    display: grid;
    place-items: center;
    margin-bottom: 4px;
  }
  h1 {
    margin: 0;
    font-size: 26px;
    letter-spacing: 0.14em;
    font-weight: 750;
  }
  .tagline {
    margin: 0;
    color: var(--ark-ink-muted);
    font-size: 13px;
    letter-spacing: 0.04em;
  }
  .hero-search {
    width: 100%;
    padding: 12px 16px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    justify-content: space-between;
    color: var(--ark-ink-muted);
    font-size: 13.5px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.05);
  }
  .hero-search:hover {
    color: var(--ark-ink);
    border-color: var(--ark-ink);
  }
  .hero-search span {
    flex: 1;
    text-align: left;
  }
  kbd {
    font-family: var(--ark-mono);
    font-size: 11px;
    padding: 2px 7px;
    border-radius: 5px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
  }
  .session-banner {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    padding: 12px 15px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
  }
  .session-info {
    display: flex;
    align-items: center;
    gap: 11px;
  }
  .session-titles {
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .session-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .status-strip,
  .quick-actions-row {
    display: flex;
    justify-content: center;
    flex-wrap: wrap;
    gap: 7px;
  }
  .pill {
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    border-radius: 99px;
    padding: 4px 12px;
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .pill b {
    color: var(--ark-ink);
  }
  .folder-name {
    max-width: 140px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .groups-stack {
    display: grid;
    gap: 16px;
  }
  .hub-group {
    display: grid;
    gap: 8px;
  }
  .group-head {
    display: flex;
    align-items: baseline;
    gap: 10px;
    flex-wrap: wrap;
  }
  .section-cap {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--ark-ink-muted);
  }
  .group-sub {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    opacity: 0.85;
  }
  .module-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(225px, 1fr));
    gap: 9px;
  }
  .module-card {
    text-align: left;
    padding: 12px 13px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    align-items: flex-start;
    gap: 11px;
  }
  .module-card:hover {
    border-color: var(--ark-line-strong);
    background: var(--ark-bg-card);
  }
  .mod-icon {
    width: 36px;
    height: 36px;
    border-radius: var(--ark-radius-sm);
    background: color-mix(in srgb, var(--ark-ink) 7%, transparent);
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }
  .mod-copy {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .mod-copy strong {
    font-size: 13.5px;
  }
  .mod-copy span {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    line-height: 1.35;
  }
  .recent-notes {
    display: grid;
    gap: 8px;
    padding-top: 4px;
  }
  .reading-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
    gap: 8px;
  }
  .reading-card {
    display: grid;
    gap: 7px;
    padding: 10px 12px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    text-align: left;
  }
  .reading-card:hover {
    border-color: var(--ark-line-strong);
  }
  .rc-top {
    display: flex;
    align-items: center;
    gap: 7px;
    min-width: 0;
  }
  .rc-top strong {
    flex: 1;
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .rc-pct {
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .rc-track {
    height: 4px;
    background: var(--ark-bg-card);
    border-radius: 99px;
    overflow: hidden;
  }
  .rc-fill {
    height: 100%;
    background: var(--ark-accent);
  }
  .note-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }
</style>
