<script lang="ts">
  import { themeStore } from "../lib/theme.svelte";
  import {
    createTab,
    workspaceStore,
    type StageDropZone,
  } from "../lib/workspace.svelte";
  import type {
    EngineSnapshot,
    HardwareTelemetry,
    InstalledPackageRecord,
    MotionTier,
    ResourceMode,
    SavedNoteSummary,
    TileLeaf,
    TileNode,
    TileTab,
  } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";
  import TileTree from "./TileTree.svelte";
  import ViewRenderer from "./ViewRenderer.svelte";

  interface Props {
    node: TileNode;
    isMultiTile: boolean;
    snapshot: EngineSnapshot | null;
    hardware: HardwareTelemetry | null;
    packages: InstalledPackageRecord[];
    notes: SavedNoteSummary[];
    motionTier: MotionTier;
    onOpenOmnibar: () => void;
    onOpenQuickCapture?: () => void;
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
    onOpenQuickCapture,
    onSetResourceMode,
    onRefreshEngine,
  }: Props = $props();

  let splitContainer = $state<HTMLDivElement | null>(null);

  function beginResize(e: PointerEvent, splitId: string, direction: "row" | "col") {
    e.preventDefault();
    const host = splitContainer;
    if (!host) return;
    const rect = host.getBoundingClientRect();

    const onMove = (ev: PointerEvent) => {
      const ratio =
        direction === "row"
          ? (ev.clientX - rect.left) / Math.max(rect.width, 1)
          : (ev.clientY - rect.top) / Math.max(rect.height, 1);
      workspaceStore.setSplitRatio(splitId, ratio);
    };
    const onUp = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      workspaceStore.saveSession();
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
  }

  function computeStageZone(
    clientX: number,
    clientY: number,
    el: HTMLElement,
    fromLeafId: string,
    targetLeafId: string,
  ): StageDropZone {
    const r = el.getBoundingClientRect();
    const rx = (clientX - r.left) / Math.max(r.width, 1);
    const ry = (clientY - r.top) / Math.max(r.height, 1);
    if (rx < 0.2) return "left";
    if (rx > 0.8) return "right";
    if (ry < 0.2) return "top";
    if (ry > 0.8) return "bottom";
    return fromLeafId === targetLeafId ? "float" : "center";
  }

  /**
   * Pure pointer-driven tab dragging (works identically in WebView2, WKWebView, Linux WebKitGTK,
   * and touchscreens without relying on HTML5 Drag-and-Drop).
   */
  function startTabPointerGesture(e: PointerEvent, leaf: TileLeaf, tab: TileTab) {
    // Middle click closes tab
    if (e.button === 1) {
      e.preventDefault();
      workspaceStore.closeTab(leaf.id, tab.id);
      return;
    }
    if (e.button !== 0) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest("button")) return;

    if (themeStore.isMobile) {
      leaf.activeTabId = tab.id;
      workspaceStore.focusLeaf(leaf.id);
      workspaceStore.saveSession();
      return;
    }

    e.preventDefault();
    const startX = e.clientX;
    const startY = e.clientY;
    let dragging = false;

    const updateHitTarget = (cx: number, cy: number) => {
      const hitElements = document.elementsFromPoint(cx, cy);

      // 1. Check if pointer is over a specific tab pill in any tab bar
      const hitTabEl = hitElements.find((el) =>
        el.hasAttribute("data-ark-tab-id"),
      ) as HTMLElement | undefined;
      if (hitTabEl) {
        const dstLeafId = hitTabEl.getAttribute("data-ark-leaf-id") ?? leaf.id;
        const dstTabId = hitTabEl.getAttribute("data-ark-tab-id") ?? "";
        const rawIdx = Number(hitTabEl.getAttribute("data-ark-tab-idx") ?? "0");
        const rect = hitTabEl.getBoundingClientRect();
        const isRightHalf = cx >= rect.left + rect.width / 2;
        if (workspaceStore.pointerDrag) {
          workspaceStore.pointerDrag.hoverTabTarget = {
            leafId: dstLeafId,
            insertIndex: isRightHalf ? rawIdx + 1 : rawIdx,
            highlightTabId: dstTabId,
            side: isRightHalf ? "right" : "left",
          };
          workspaceStore.pointerDrag.hoverStageTarget = null;
        }
        return;
      }

      // 2. Check if pointer is over empty space inside a tile's tab bar
      const hitTabBarEl = hitElements.find((el) =>
        el.hasAttribute("data-ark-tabbar-leaf"),
      ) as HTMLElement | undefined;
      if (hitTabBarEl) {
        const dstLeafId = hitTabBarEl.getAttribute("data-ark-tabbar-leaf") ?? leaf.id;
        const tabCount = Number(hitTabBarEl.getAttribute("data-ark-tab-count") ?? "0");
        if (workspaceStore.pointerDrag) {
          workspaceStore.pointerDrag.hoverTabTarget = {
            leafId: dstLeafId,
            insertIndex: tabCount,
          };
          workspaceStore.pointerDrag.hoverStageTarget = null;
        }
        return;
      }

      // 3. Check if pointer is over a tile's content stage (edge split or pop-out / move)
      const hitStageEl = hitElements.find((el) =>
        el.hasAttribute("data-ark-stage-leaf"),
      ) as HTMLElement | undefined;
      if (hitStageEl) {
        const dstLeafId = hitStageEl.getAttribute("data-ark-stage-leaf") ?? leaf.id;
        const zone = computeStageZone(cx, cy, hitStageEl, leaf.id, dstLeafId);
        if (workspaceStore.pointerDrag) {
          workspaceStore.pointerDrag.hoverTabTarget = null;
          workspaceStore.pointerDrag.hoverStageTarget = { leafId: dstLeafId, zone };
        }
        return;
      }

      // 4. Outside any tile (e.g. over Waybar or Dock) -> pop out as floating window
      if (workspaceStore.pointerDrag) {
        workspaceStore.pointerDrag.hoverTabTarget = null;
        workspaceStore.pointerDrag.hoverStageTarget = { leafId: leaf.id, zone: "float" };
      }
    };

    const onMove = (ev: PointerEvent) => {
      const dist = Math.hypot(ev.clientX - startX, ev.clientY - startY);
      if (!dragging && dist >= 5) {
        dragging = true;
        document.body.style.cursor = "grabbing";
        workspaceStore.pointerDrag = {
          fromLeafId: leaf.id,
          tabId: tab.id,
          title: tab.title,
          icon: tab.icon,
          clientX: ev.clientX,
          clientY: ev.clientY,
          hoverTabTarget: null,
          hoverStageTarget: null,
        };
      }
      if (dragging && workspaceStore.pointerDrag) {
        workspaceStore.pointerDrag.clientX = ev.clientX;
        workspaceStore.pointerDrag.clientY = ev.clientY;
        updateHitTarget(ev.clientX, ev.clientY);
      }
    };

    const onUp = (ev: PointerEvent) => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("pointercancel", onUp);
      document.body.style.cursor = "";

      if (!dragging) {
        // Simple click -> focus tab
        leaf.activeTabId = tab.id;
        workspaceStore.focusLeaf(leaf.id);
        workspaceStore.saveSession();
        return;
      }

      const drag = workspaceStore.pointerDrag;
      workspaceStore.pointerDrag = null;
      if (!drag) return;

      if (drag.hoverTabTarget) {
        workspaceStore.reorderOrMoveTab(
          drag.fromLeafId,
          drag.tabId,
          drag.hoverTabTarget.leafId,
          drag.hoverTabTarget.insertIndex,
        );
      } else if (drag.hoverStageTarget) {
        workspaceStore.dropTabOnTarget(
          drag.fromLeafId,
          drag.tabId,
          drag.hoverStageTarget.leafId,
          drag.hoverStageTarget.zone,
          ev.clientX,
          ev.clientY,
        );
      }
    };

    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  }
</script>

{#if node.type === "split"}
  <div bind:this={splitContainer} class="split-box split-{node.direction}">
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
        {onOpenQuickCapture}
        {onSetResourceMode}
        {onRefreshEngine}
      />
    </div>

    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div
      class="splitter splitter-{node.direction}"
      onpointerdown={(e) => beginResize(e, node.id, node.direction)}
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
        {onOpenQuickCapture}
        {onSetResourceMode}
        {onRefreshEngine}
      />
    </div>
  </div>
{:else}
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <section
    class={[
      "tile-leaf",
      themeStore.isMobile && "mobile-leaf",
      workspaceStore.currentDesktop.activeLeafId === node.id && isMultiTile && "focused",
    ]}
    onpointerdown={() => workspaceStore.focusLeaf(node.id)}
  >
    {#if !workspaceStore.zenMode && (!themeStore.isMobile || node.tabs.length > 1)}
      <div
        class={[
          "tile-tabbar",
          workspaceStore.pointerDrag?.hoverTabTarget?.leafId === node.id &&
            !workspaceStore.pointerDrag?.hoverTabTarget?.highlightTabId &&
            "tabbar-drop-active",
        ]}
        data-ark-tabbar-leaf={node.id}
        data-ark-tab-count={node.tabs.length}
      >
        <div class="tabs-scroll" role="tablist">
          {#each node.tabs as tab, tabIdx (tab.id)}
            <div
              class={[
                "tab-pill",
                tab.id === node.activeTabId && "active",
                workspaceStore.pointerDrag?.tabId === tab.id && "being-dragged",
                workspaceStore.pointerDrag?.hoverTabTarget?.highlightTabId === tab.id &&
                  workspaceStore.pointerDrag?.hoverTabTarget?.side === "left" &&
                  "drop-left",
                workspaceStore.pointerDrag?.hoverTabTarget?.highlightTabId === tab.id &&
                  workspaceStore.pointerDrag?.hoverTabTarget?.side === "right" &&
                  "drop-right",
              ]}
              data-ark-leaf-id={node.id}
              data-ark-tab-id={tab.id}
              data-ark-tab-idx={tabIdx}
              role="tab"
              tabindex="0"
              aria-selected={tab.id === node.activeTabId}
              title="Drag to reorder, drag to edge to split, or drag down to pop out as inner window"
              onpointerdown={(e) => startTabPointerGesture(e, node, tab)}
              onkeydown={(e) => {
                if (e.key === "Enter") {
                  node.activeTabId = tab.id;
                  workspaceStore.focusLeaf(node.id);
                }
              }}
            >
              <ArkIcon name={tab.icon} size={13} {motionTier} />
              <span class="tab-label">{tab.title}</span>
              {#if !themeStore.isMobile}
                <button
                  type="button"
                  class="tab-float"
                  title="Detach into Inner Floating Window"
                  onclick={(e) => {
                    e.stopPropagation();
                    workspaceStore.popOutTabToFloating(node.id, tab.id);
                  }}
                >
                  <ArkIcon name="ui-external-link" size={11} motionTier="off" />
                </button>
              {/if}
              <button
                type="button"
                class={["tab-close", themeStore.isMobile && "mobile-visible"]}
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

        {#if !themeStore.isMobile}
          <div class="tile-controls">
            <button
              type="button"
              title="Pop Out Active Tab as Inner Floating Window"
              onclick={() => workspaceStore.popOutTabToFloating(node.id, node.activeTabId)}
            >
              <ArkIcon name="ui-external-link" size={13} {motionTier} />
            </button>
            <button
              type="button"
              title="Split Right ({themeStore.config.shortcuts.splitRight})"
              onclick={() => workspaceStore.splitLeaf(node.id, "row")}
            >
              <span class="split-glyph split-glyph-v"></span>
            </button>
            <button
              type="button"
              title="Split Down ({themeStore.config.shortcuts.splitDown})"
              onclick={() => workspaceStore.splitLeaf(node.id, "col")}
            >
              <span class="split-glyph split-glyph-h"></span>
            </button>
            {#if isMultiTile || workspaceStore.currentDesktop.zoomedLeafId}
              <button
                type="button"
                title="Maximize / Restore Tile ({themeStore.config.shortcuts.zoomTile})"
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
        {/if}
      </div>
    {/if}

    <div class="tile-stage" data-ark-stage-leaf={node.id}>
      {#if workspaceStore.pointerDrag?.hoverStageTarget?.leafId === node.id}
        {#each [workspaceStore.pointerDrag.hoverStageTarget.zone] as activeZone}
          <div class="snap-indicator snap-{activeZone}">
            <span>
              {#if activeZone === "float"}
                Pop Out as Inner Floating Window
              {:else if activeZone === "center"}
                Move Tab into This Tile
              {:else}
                Split {activeZone.toUpperCase()}
              {/if}
            </span>
          </div>
        {/each}
      {/if}

      {#if (node.tabs.find((t) => t.id === node.activeTabId) ?? node.tabs[0])}
        {#each [node.tabs.find((t) => t.id === node.activeTabId) ?? node.tabs[0]] as activeTab (activeTab.id)}
          <ViewRenderer
            tab={activeTab}
            {snapshot}
            {hardware}
            {packages}
            {notes}
            {motionTier}
            {onOpenOmnibar}
            {onOpenQuickCapture}
            {onSetResourceMode}
            {onRefreshEngine}
          />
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
    touch-action: none;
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
  .tile-leaf.mobile-leaf {
    border: none;
    border-radius: 0;
  }
  .tile-leaf.focused {
    border-width: var(--ark-active-border);
    border-color: var(--ark-accent);
  }
  .tile-tabbar {
    height: 34px;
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
  .tile-tabbar.tabbar-drop-active {
    background: color-mix(in srgb, var(--ark-accent) 10%, var(--ark-bg-elev));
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
    gap: 5px;
    padding: 3px 5px 3px 9px;
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
    color: var(--ark-ink-muted);
    cursor: grab;
    max-width: 215px;
    flex-shrink: 0;
    border: 1px solid transparent;
    position: relative;
    touch-action: none;
  }
  .tab-pill.being-dragged {
    opacity: 0.4;
  }
  .tab-pill.drop-left::before {
    content: "";
    position: absolute;
    left: -2px;
    top: 3px;
    bottom: 3px;
    width: 3px;
    border-radius: 99px;
    background: var(--ark-accent);
  }
  .tab-pill.drop-right::after {
    content: "";
    position: absolute;
    right: -3px;
    top: 3px;
    bottom: 3px;
    width: 3px;
    border-radius: 99px;
    background: var(--ark-accent);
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
  .tab-float,
  .tab-close {
    padding: 2px;
    opacity: 0;
    border-radius: 4px;
  }
  .tab-pill:hover .tab-float,
  .tab-pill:hover .tab-close,
  .tab-pill.active .tab-close,
  .tab-close.mobile-visible {
    opacity: 0.7;
  }
  .tab-float:hover,
  .tab-close:hover {
    opacity: 1 !important;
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
    background: color-mix(in srgb, var(--ark-accent) 16%, transparent);
    border: 2px dashed var(--ark-accent);
    border-radius: var(--ark-radius);
    pointer-events: none;
    z-index: 25;
    display: grid;
    place-items: center;
    font-weight: 650;
    font-size: 13px;
  }
  .snap-center {
    inset: 14px;
  }
  .snap-float {
    width: min(440px, 72%);
    height: min(300px, 68%);
    margin: auto;
    inset: 0;
    box-shadow: 0 20px 50px rgba(0, 0, 0, 0.25);
  }
  .snap-left {
    top: 8px;
    bottom: 8px;
    left: 8px;
    width: 46%;
  }
  .snap-right {
    top: 8px;
    bottom: 8px;
    right: 8px;
    width: 46%;
  }
  .snap-top {
    top: 8px;
    left: 8px;
    right: 8px;
    height: 46%;
  }
  .snap-bottom {
    bottom: 8px;
    left: 8px;
    right: 8px;
    height: 46%;
  }
</style>
