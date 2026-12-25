<script lang="ts">
  import { createTab, workspaceStore } from "../lib/workspace.svelte";
  import type {
    EngineSnapshot,
    HardwareTelemetry,
    InstalledPackageRecord,
    MotionTier,
    ResourceMode,
    SavedNoteSummary,
    TileNode,
  } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";
  import TileTree from "./TileTree.svelte";
  import BridgeView from "../views/BridgeView.svelte";
  import LibraryView from "../views/LibraryView.svelte";
  import ReaderView from "../views/ReaderView.svelte";
  import AtlasView from "../views/AtlasView.svelte";
  import VaultView from "../views/VaultView.svelte";
  import LearnView from "../views/LearnView.svelte";
  import ToolboxView from "../views/ToolboxView.svelte";
  import PackagesView from "../views/PackagesView.svelte";
  import PorterView from "../views/PorterView.svelte";
  import ConsoleView from "../views/ConsoleView.svelte";
  import SettingsView from "../views/SettingsView.svelte";

  interface Props {
    node: TileNode;
    isMultiTile: boolean;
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
    node,
    isMultiTile,
    snapshot,
    hardware,
    packages,
    notes,
    motionTier,
    onOpenOmnibar,
    onSetResourceMode,
    onRefreshEngine,
  }: Props = $props();

  let splitContainer = $state<HTMLDivElement | null>(null);
  let snapZone = $state<"center" | "left" | "right" | "top" | "bottom" | null>(null);

  function beginResize(e: MouseEvent, splitId: string, direction: "row" | "col") {
    e.preventDefault();
    const host = splitContainer;
    if (!host) return;
    const rect = host.getBoundingClientRect();

    const onMove = (ev: MouseEvent) => {
      const ratio =
        direction === "row"
          ? (ev.clientX - rect.left) / Math.max(rect.width, 1)
          : (ev.clientY - rect.top) / Math.max(rect.height, 1);
      workspaceStore.setSplitRatio(splitId, ratio);
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
      workspaceStore.saveSession();
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  }

  function computeDropZone(
    e: DragEvent,
    el: HTMLElement,
  ): "center" | "left" | "right" | "top" | "bottom" {
    const r = el.getBoundingClientRect();
    const rx = (e.clientX - r.left) / Math.max(r.width, 1);
    const ry = (e.clientY - r.top) / Math.max(r.height, 1);
    if (rx < 0.22) return "left";
    if (rx > 0.78) return "right";
    if (ry < 0.22) return "top";
    if (ry > 0.78) return "bottom";
    return "center";
  }
</script>

{#if node.type === "split"}
  <div
    bind:this={splitContainer}
    class="split-box split-{node.direction}"
  >
    <div class="split-pane" style="flex: {node.ratio} 1 0%">
      <TileTree
        node={node.first}
        {isMultiTile}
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

    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="splitter splitter-{node.direction}"
      onmousedown={(e) => beginResize(e, node.id, node.direction)}
    ></div>

    <div class="split-pane" style="flex: {1 - node.ratio} 1 0%">
      <TileTree
        node={node.second}
        {isMultiTile}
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
  </div>
{:else}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <section
    class={["tile-leaf", workspaceStore.currentDesktop.activeLeafId === node.id && isMultiTile && "focused"]}
    onmousedown={() => workspaceStore.focusLeaf(node.id)}
    ondragover={(e) => {
      if (!workspaceStore.draggedTab) return;
      e.preventDefault();
      snapZone = computeDropZone(e, e.currentTarget as HTMLElement);
    }}
    ondragleave={(e) => {
      if (!(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node | null)) {
        snapZone = null;
      }
    }}
    ondrop={(e) => {
      e.preventDefault();
      const dragged = workspaceStore.draggedTab;
      const zone = snapZone ?? "center";
      snapZone = null;
      workspaceStore.draggedTab = null;
      if (dragged) {
        workspaceStore.dropTabOnTarget(dragged.fromLeafId, dragged.tabId, node.id, zone);
      }
    }}
  >
    {#if !workspaceStore.zenMode}
      <div class="tile-tabbar">
        <div class="tabs-scroll" role="tablist">
          {#each node.tabs as tab}
            <div
              class={["tab-pill", tab.id === node.activeTabId && "active"]}
              draggable="true"
              role="tab"
              tabindex="0"
              aria-selected={tab.id === node.activeTabId}
              ondragstart={() => {
                workspaceStore.draggedTab = { fromLeafId: node.id, tabId: tab.id };
              }}
              ondragend={() => {
                workspaceStore.draggedTab = null;
                snapZone = null;
              }}
              onclick={() => {
                node.activeTabId = tab.id;
                workspaceStore.focusLeaf(node.id);
                workspaceStore.saveSession();
              }}
              onkeydown={(e) => {
                if (e.key === "Enter") {
                  node.activeTabId = tab.id;
                  workspaceStore.focusLeaf(node.id);
                }
              }}
            >
              <ArkIcon name={tab.icon} size={13} {motionTier} />
              <span class="tab-label">{tab.title}</span>
              <button
                type="button"
                class="tab-close"
                title="Close Tab"
                onclick={(e) => {
                  e.stopPropagation();
                  workspaceStore.closeTab(node.id, tab.id);
                }}
              >
                <ArkIcon name="ui-close" size={11} motionTier="off" />
              </button>
            </div>
          {/each}

          <button
            type="button"
            class="new-tab-btn"
            title="New Tab"
            onclick={() => {
              const t = createTab("bridge");
              node.tabs.push(t);
              node.activeTabId = t.id;
              workspaceStore.focusLeaf(node.id);
              workspaceStore.saveSession();
            }}
          >
            <ArkIcon name="ui-plus" size={13} {motionTier} />
          </button>
        </div>

        <div class="tile-controls">
          <button
            type="button"
            title="Split Right (Alt+\)"
            onclick={() => workspaceStore.splitLeaf(node.id, "row")}
          >
            <span class="split-glyph split-glyph-v"></span>
          </button>
          <button
            type="button"
            title="Split Down (Alt+-)"
            onclick={() => workspaceStore.splitLeaf(node.id, "col")}
          >
            <span class="split-glyph split-glyph-h"></span>
          </button>
          {#if isMultiTile || workspaceStore.currentDesktop.zoomedLeafId}
            <button
              type="button"
              title="Maximize / Restore Tile (Alt+F)"
              onclick={() => workspaceStore.toggleZoomLeaf(node.id)}
            >
              <ArkIcon name="ui-fullscreen" size={13} {motionTier} />
            </button>
            <button
              type="button"
              title="Close Tile"
              onclick={() => workspaceStore.closeLeaf(node.id)}
            >
              <ArkIcon name="ui-close" size={13} {motionTier} />
            </button>
          {/if}
        </div>
      </div>
    {/if}

    <div class="tile-stage">
      {#if snapZone}
        <div class="snap-indicator snap-{snapZone}"></div>
      {/if}

      {#if (node.tabs.find((t) => t.id === node.activeTabId) ?? node.tabs[0])}
        {#each [node.tabs.find((t) => t.id === node.activeTabId) ?? node.tabs[0]] as activeTab (activeTab.id)}
        {#if activeTab.kind === "bridge"}
          <BridgeView {snapshot} {notes} {motionTier} {onOpenOmnibar} />
        {:else if activeTab.kind === "library"}
          <LibraryView {packages} {motionTier} {onRefreshEngine} />
        {:else if activeTab.kind === "reader"}
          <ReaderView tab={activeTab} {motionTier} {onRefreshEngine} />
        {:else if activeTab.kind === "atlas"}
          <AtlasView initialQuery={activeTab.initialQuery} {motionTier} {onRefreshEngine} />
        {:else if activeTab.kind === "vault"}
          <VaultView initialNotePath={activeTab.notePath} {notes} {motionTier} {onRefreshEngine} />
        {:else if activeTab.kind === "learn"}
          <LearnView {motionTier} {onRefreshEngine} />
        {:else if activeTab.kind === "toolbox"}
          <ToolboxView {motionTier} />
        {:else if activeTab.kind === "packages"}
          <PackagesView
            {snapshot}
            {hardware}
            installed={packages}
            {motionTier}
            {onSetResourceMode}
            {onRefreshEngine}
          />
        {:else if activeTab.kind === "porter"}
          <PorterView installed={packages} {motionTier} {onRefreshEngine} />
        {:else if activeTab.kind === "console"}
          <ConsoleView {snapshot} {hardware} {onSetResourceMode} />
        {:else if activeTab.kind === "settings"}
          <SettingsView {motionTier} />
        {/if}
        {/each}
      {/if}
    </div>
  </section>
{/if}

<style>
  .split-box {
    width: 100%;
    height: 100%;
    display: flex;
    overflow: hidden;
  }
  .split-row {
    flex-direction: row;
  }
  .split-col {
    flex-direction: column;
  }
  .split-pane {
    min-width: 0;
    min-height: 0;
    display: flex;
  }
  .splitter {
    flex-shrink: 0;
    position: relative;
    z-index: 10;
  }
  .splitter-row {
    width: max(var(--ark-gap), 5px);
    cursor: col-resize;
  }
  .splitter-col {
    height: max(var(--ark-gap), 5px);
    cursor: row-resize;
  }
  .splitter:hover::after {
    content: "";
    position: absolute;
    inset: 2px;
    background: var(--ark-line-strong);
    border-radius: 99px;
  }
  .tile-leaf {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    overflow: hidden;
    position: relative;
  }
  .tile-leaf.focused {
    border-width: var(--ark-active-border);
    border-color: var(--ark-accent);
  }
  .tile-tabbar {
    height: 33px;
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 0 6px;
    background: var(--ark-bg-elev);
    border-bottom: 1px solid var(--ark-line);
    gap: 6px;
    flex-shrink: 0;
    user-select: none;
  }
  .tabs-scroll {
    display: flex;
    align-items: center;
    gap: 3px;
    overflow-x: auto;
    min-width: 0;
    flex: 1;
  }
  .tabs-scroll::-webkit-scrollbar {
    height: 0;
  }
  .tab-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 3px 6px 3px 9px;
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
    color: var(--ark-ink-muted);
    cursor: pointer;
    max-width: 195px;
    flex-shrink: 0;
    border: 1px solid transparent;
  }
  .tab-pill:hover {
    color: var(--ark-ink);
    background: color-mix(in srgb, var(--ark-ink) 6%, transparent);
  }
  .tab-pill.active {
    background: var(--ark-bg-card);
    color: var(--ark-ink);
    border-color: var(--ark-line);
    font-weight: 600;
  }
  .tab-label {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .tab-close {
    padding: 2px;
    opacity: 0.55;
    border-radius: 4px;
  }
  .tab-close:hover {
    opacity: 1;
  }
  .new-tab-btn {
    padding: 4px;
    color: var(--ark-ink-muted);
  }
  .tile-controls {
    display: flex;
    align-items: center;
    gap: 2px;
  }
  .tile-controls button {
    padding: 4px;
    color: var(--ark-ink-muted);
  }
  .split-glyph {
    width: 12px;
    height: 11px;
    border: 1.4px solid currentColor;
    border-radius: 2px;
    position: relative;
    display: inline-block;
  }
  .split-glyph-v::after {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    left: 50%;
    width: 1.4px;
    background: currentColor;
  }
  .split-glyph-h::after {
    content: "";
    position: absolute;
    left: 0;
    right: 0;
    top: 50%;
    height: 1.4px;
    background: currentColor;
  }
  .tile-stage {
    flex: 1;
    min-height: 0;
    position: relative;
    overflow: hidden;
  }
  .snap-indicator {
    position: absolute;
    background: color-mix(in srgb, var(--ark-accent) 22%, transparent);
    border: 2px dashed var(--ark-accent);
    border-radius: var(--ark-radius-sm);
    pointer-events: none;
    z-index: 25;
  }
  .snap-center { inset: 10px; }
  .snap-left { top: 8px; bottom: 8px; left: 8px; width: 45%; }
  .snap-right { top: 8px; bottom: 8px; right: 8px; width: 45%; }
  .snap-top { top: 8px; left: 8px; right: 8px; height: 45%; }
  .snap-bottom { bottom: 8px; left: 8px; right: 8px; height: 45%; }
</style>
