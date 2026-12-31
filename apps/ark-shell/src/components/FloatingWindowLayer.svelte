<script lang="ts">
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    EngineSnapshot,
    FloatingWindow,
    HardwareTelemetry,
    InstalledPackageRecord,
    MotionTier,
    ResourceMode,
    SavedNoteSummary,
  } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";
  import ViewRenderer from "./ViewRenderer.svelte";

  interface Props {
    snapshot: EngineSnapshot | null;
    hardware: HardwareTelemetry | null;
    packages: InstalledPackageRecord[];
    notes: SavedNoteSummary[];
    motionTier: MotionTier;
    onOpenOmnibar: () => void;
    onSetResourceMode: (mode: ResourceMode) => void;
    onRefreshEngine: () => Promise<void>;
  }

  let {
    snapshot,
    hardware,
    packages,
    notes,
    motionTier,
    onOpenOmnibar,
    onSetResourceMode,
    onRefreshEngine,
  }: Props = $props();

  function startMove(e: PointerEvent, win: FloatingWindow) {
    const target = e.target as HTMLElement | null;
    if (target?.closest("button")) return;
    e.preventDefault();
    workspaceStore.focusFloating(win.id);
    const startX = e.clientX;
    const startY = e.clientY;
    const origX = win.x;
    const origY = win.y;

    const onMove = (ev: PointerEvent) => {
      win.x = Math.max(8, Math.min(window.innerWidth - 160, origX + (ev.clientX - startX)));
      win.y = Math.max(40, Math.min(window.innerHeight - 80, origY + (ev.clientY - startY)));
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      workspaceStore.saveSession();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  }

  function startResize(e: PointerEvent, win: FloatingWindow) {
    e.preventDefault();
    e.stopPropagation();
    workspaceStore.focusFloating(win.id);
    const startX = e.clientX;
    const startY = e.clientY;
    const origW = win.width;
    const origH = win.height;

    const onMove = (ev: PointerEvent) => {
      win.width = Math.max(300, Math.min(window.innerWidth - 32, origW + (ev.clientX - startX)));
      win.height = Math.max(240, Math.min(window.innerHeight - 56, origH + (ev.clientY - startY)));
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      workspaceStore.saveSession();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  }
</script>

{#each workspaceStore.visibleFloatingWindows as win (win.id)}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class={["floating-win", win.pinned && "is-pinned"]}
    style="left: {win.x}px; top: {win.y}px; width: {win.width}px; height: {win.height}px; z-index: {40 + win.zIndex};"
    onpointerdown={() => workspaceStore.focusFloating(win.id)}
  >
    <header class="float-bar" onpointerdown={(e) => startMove(e, win)}>
      <div class="float-title">
        <ArkIcon name={win.tab.icon} size={14} {motionTier} />
        <span>{win.tab.title}</span>
      </div>
      <div class="float-actions">
        <button
          type="button"
          class={[win.pinned && "pin-active"]}
          title={win.pinned ? "Unpin from all workspaces" : "Pin across all workspaces"}
          onclick={() => workspaceStore.togglePinFloating(win.id)}
        >
          <ArkIcon name="map-pin" size={13} motionTier="off" />
        </button>
        <button
          type="button"
          title="Dock into Active Tile Tab"
          onclick={() => workspaceStore.dockFloatingBackToTile(win.id, false)}
        >
          <ArkIcon name="act-import" size={13} {motionTier} />
        </button>
        <button
          type="button"
          title="Dock as Side-by-Side Split Tile"
          onclick={() => workspaceStore.dockFloatingBackToTile(win.id, true)}
        >
          <ArkIcon name="ui-sidebar" size={13} {motionTier} />
        </button>
        <button
          type="button"
          title="Close Floating Window"
          onclick={() => workspaceStore.closeFloating(win.id)}
        >
          <ArkIcon name="ui-close" size={13} motionTier="off" />
        </button>
      </div>
    </header>

    <div class="float-content">
      <ViewRenderer
        tab={win.tab}
        isFloating={true}
        {snapshot}
        {hardware}
        {packages}
        {notes}
        {motionTier}
        {onOpenOmnibar}
        {onSetResourceMode}
        {onRefreshEngine}
      />
    </div>

    <div
      class="resize-corner"
      title="Drag to resize window"
      onpointerdown={(e) => startResize(e, win)}
    ></div>
  </div>
{/each}

<style>
  .floating-win {
    position: fixed;
    display: flex;
    flex-direction: column;
    background: var(--ark-bg-card);
    border: 1.5px solid var(--ark-accent);
    border-radius: var(--ark-radius);
    box-shadow: 0 24px 64px rgba(0, 0, 0, 0.38);
    overflow: hidden;
  }
  .float-bar {
    height: 34px;
    padding: 0 8px 0 11px;
    background: var(--ark-bg-elev);
    border-bottom: 1px solid var(--ark-line);
    display: flex;
    justify-content: space-between;
    align-items: center;
    cursor: grab;
    user-select: none;
    flex-shrink: 0;
  }
  .float-bar:active {
    cursor: grabbing;
  }
  .float-title {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 12.5px;
    font-weight: 640;
    min-width: 0;
  }
  .float-title span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .float-actions {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .float-actions button {
    padding: 4px;
    color: var(--ark-ink-muted);
  }
  .float-actions button.pin-active {
    color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 16%, transparent);
    border-radius: 5px;
  }
  .floating-win.is-pinned {
    box-shadow: 0 26px 70px rgba(0, 0, 0, 0.44);
  }
  .float-content {
    flex: 1;
    min-height: 0;
    overflow: hidden;
    position: relative;
  }
  .resize-corner {
    position: absolute;
    right: 0;
    bottom: 0;
    width: 16px;
    height: 16px;
    cursor: nwse-resize;
    background: linear-gradient(
      135deg,
      transparent 52%,
      var(--ark-line-strong) 52%,
      var(--ark-line-strong) 64%,
      transparent 64%,
      transparent 76%,
      var(--ark-line-strong) 76%
    );
  }
</style>
