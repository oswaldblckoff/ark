<script lang="ts">
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { EngineSnapshot, MotionTier, SavedNoteSummary, ViewKind } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    snapshot: EngineSnapshot | null;
    notes: SavedNoteSummary[];
    motionTier: MotionTier;
    onOpenOmnibar: () => void;
  }

  let { snapshot, notes, motionTier, onOpenOmnibar }: Props = $props();

  const TILES: { kind: ViewKind; title: string; sub: string; icon: string }[] = [
    { kind: "library", title: "Library", sub: "ZIM · EPUB · PDF · Markdown", icon: "nav-library" },
    { kind: "atlas", title: "Atlas & Maps", sub: "Graph & PMTiles Vector Maps", icon: "nav-atlas" },
    { kind: "vault", title: "Vault & Clipper", sub: "Notes · [[Backlinks]] · Web Clips", icon: "nav-vault" },
    { kind: "learn", title: "ARK Learn", sub: "FSRS-4.5 Cards & Offline Courses", icon: "nav-learn" },
    { kind: "toolbox", title: "Toolbox", sub: "Calc · Units · Cyber · Field Ref", icon: "nav-toolbox" },
    { kind: "packages", title: "Packages", sub: "Mirrors & Resource Budget Bar", icon: "nav-packages" },
    { kind: "porter", title: "ARK Porter", sub: "USB · Wi-Fi QR · ESP32 .arkmicro", icon: "nav-porter" },
    { kind: "settings", title: "Appearance", sub: "Profiles · Themes · JSON Dotfiles", icon: "nav-settings" },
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
        <ArkIcon name="logo-mark" size={44} {motionTier} />
      </div>
      <h1>ARK</h1>
      <p class="tagline">Preserve. Connect. Explore.</p>
    </div>

    <button type="button" class="hero-search" onclick={onOpenOmnibar}>
      <ArkIcon name="act-search" size={18} {motionTier} />
      <span>Search civilization archives, compute expressions, or run :commands…</span>
      <kbd>Ctrl K</kbd>
    </button>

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
          <b>{snapshot.catalog_document_count}</b> indexed articles
        </button>
        <button type="button" class="pill" onclick={() => workspaceStore.openView("atlas")}>
          <ArkIcon name="node-concept" size={14} {motionTier} />
          <b>{snapshot.graph_node_count}</b> graph nodes
        </button>
        <button type="button" class="pill" onclick={() => workspaceStore.openView("learn")}>
          <ArkIcon name="learn-cards-horizontal" size={14} {motionTier} />
          <b>{snapshot.flashcard_due_count}</b> cards due today
        </button>
        <button type="button" class="pill" onclick={() => workspaceStore.openView("packages")}>
          <ArkIcon name="res-disk" size={14} {motionTier} />
          Budget: <b>{(snapshot.budget_report.storage.utilization_permille / 10).toFixed(1)}%</b>
        </button>
      </div>
    {/if}

    <div class="module-grid">
      {#each TILES as tile}
        <button
          type="button"
          class="module-card"
          title="Click to open · Shift+Click to split side-by-side"
          onclick={(e) => launch(e, tile.kind)}
        >
          <span class="mod-icon">
            <ArkIcon name={tile.icon} size={22} {motionTier} />
          </span>
          <div class="mod-copy">
            <strong>{tile.title}</strong>
            <span>{tile.sub}</span>
          </div>
        </button>
      {/each}
    </div>

    {#if notes.length > 0}
      <div class="recent-notes">
        <span class="section-cap">Continue Reading</span>
        <div class="note-chips">
          {#each notes.slice(0, 4) as n}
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
              <ArkIcon name={n.kind === "clip" ? "src-webclip" : "src-note"} size={14} {motionTier} />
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
    place-items: center;
    padding: 28px 20px;
  }
  .bridge-inner {
    width: min(760px, 100%);
    display: grid;
    gap: 18px;
  }
  .hero {
    text-align: center;
    display: grid;
    justify-items: center;
    gap: 4px;
  }
  .hero-mark {
    width: 64px;
    height: 64px;
    border-radius: calc(var(--ark-radius) + 4px);
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    display: grid;
    place-items: center;
    margin-bottom: 6px;
  }
  h1 {
    margin: 0;
    font-size: 28px;
    letter-spacing: 0.14em;
    font-weight: 750;
  }
  .tagline {
    margin: 0;
    color: var(--ark-ink-muted);
    font-size: 13.5px;
    letter-spacing: 0.04em;
  }
  .hero-search {
    width: 100%;
    padding: 13px 16px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    justify-content: space-between;
    color: var(--ark-ink-muted);
    font-size: 14px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.06);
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
  .status-strip {
    display: flex;
    justify-content: center;
    flex-wrap: wrap;
    gap: 8px;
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
  .module-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(175px, 1fr));
    gap: 10px;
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
    line-height: 1.3;
  }
  .recent-notes {
    display: grid;
    gap: 8px;
    padding-top: 4px;
  }
  .section-cap {
    font-size: 11px;
    font-weight: 700;
    letter-spacing: 0.1em;
    text-transform: uppercase;
    color: var(--ark-ink-muted);
  }
  .note-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }
</style>
