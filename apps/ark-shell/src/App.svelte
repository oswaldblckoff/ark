<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { matchesShortcut, themeStore } from "./lib/theme.svelte";
  import { collectLeaves, workspaceStore } from "./lib/workspace.svelte";
  import type {
    EngineSnapshot,
    HardwareTelemetry,
    IndexProgress,
    InstalledPackageRecord,
    MotionTier,
    ResourceMode,
    SavedNoteSummary,
    TileNode,
  } from "./lib/types";
  import Waybar from "./components/Waybar.svelte";
  import NavDock from "./components/NavDock.svelte";
  import TileTree from "./components/TileTree.svelte";
  import FloatingWindowLayer from "./components/FloatingWindowLayer.svelte";
  import CommandPalette from "./components/CommandPalette.svelte";
  import QuickCaptureModal from "./components/QuickCaptureModal.svelte";
  import ContextMenu from "./components/ContextMenu.svelte";
  import ArkIcon from "./components/ArkIcon.svelte";
  import ArkLottie from "./components/ArkLottie.svelte";

  let snapshot = $state<EngineSnapshot | null>(null);
  let hardware = $state<HardwareTelemetry | null>(null);
  let packages = $state<InstalledPackageRecord[]>([]);
  let notes = $state<SavedNoteSummary[]>([]);
  let omnibarOpen = $state(false);
  let quickCaptureOpen = $state(false);
  let bgIndexProgress = $state<IndexProgress | null>(null);
  let bgIndexPaused = $state(false);
  let showSplash = $state(themeStore.config.showSplashOnBoot);

  async function toggleBgIndexPause() {
    bgIndexPaused = !bgIndexPaused;
    if (bgIndexPaused) {
      await invoke("flush_background_indexing").catch(() => {});
      void refreshEngine();
    }
  }

  const motionTier = $derived<MotionTier>(snapshot?.motion_tier ?? "essential");
  const leavesCount = $derived(collectLeaves(workspaceStore.currentDesktop.root).length);
  const visibleTree = $derived.by<TileNode>(() => {
    // On mobile / narrow viewports, collapse split panes into the single active pane
    // while keeping the desktop split tree intact when resizing back up.
    if (themeStore.isMobile) {
      return workspaceStore.activeLeaf;
    }
    const d = workspaceStore.currentDesktop;
    if (d.zoomedLeafId) {
      const zoomed = collectLeaves(d.root).find((l) => l.id === d.zoomedLeafId);
      if (zoomed) return zoomed;
    }
    return d.root;
  });

  async function refreshEngine() {
    try {
      const [snap, hw, pkgs, noteList] = await Promise.all([
        invoke<EngineSnapshot>("get_engine_snapshot"),
        invoke<HardwareTelemetry>("get_hardware_telemetry"),
        invoke<InstalledPackageRecord[]>("list_installed_packages"),
        invoke<SavedNoteSummary[]>("list_vault_notes"),
      ]);
      snapshot = snap;
      hardware = hw;
      packages = pkgs;
      notes = noteList;
    } catch {
      // Non-Tauri browser preview fallback
    }
  }

  async function setResourceMode(mode: ResourceMode) {
    try {
      snapshot = await invoke<EngineSnapshot>("set_resource_mode", { mode });
    } catch {}
  }

  function isTypingInField(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    return (
      target.tagName === "INPUT" ||
      target.tagName === "TEXTAREA" ||
      target.tagName === "SELECT" ||
      target.isContentEditable
    );
  }

  function handleGlobalShortcuts(e: KeyboardEvent) {
    const sc = themeStore.config.shortcuts;
    const hasModifier = e.ctrlKey || e.metaKey || e.altKey || e.key.startsWith("F");
    if (!hasModifier && isTypingInField(e.target)) return;

    if (
      matchesShortcut(e, sc.omnibar) ||
      ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "p")
    ) {
      e.preventDefault();
      omnibarOpen = !omnibarOpen;
      return;
    }
    if (matchesShortcut(e, sc.quickCapture)) {
      e.preventDefault();
      quickCaptureOpen = !quickCaptureOpen;
      return;
    }
    if (matchesShortcut(e, sc.newNote)) {
      e.preventDefault();
      workspaceStore.openView("vault");
      return;
    }
    if (matchesShortcut(e, sc.settings)) {
      e.preventDefault();
      workspaceStore.openView("settings");
      return;
    }
    if (matchesShortcut(e, sc.toggleTheme)) {
      e.preventDefault();
      themeStore.toggleLightDark();
      return;
    }
    if (matchesShortcut(e, sc.zenMode)) {
      e.preventDefault();
      workspaceStore.zenMode = !workspaceStore.zenMode;
      return;
    }
    if (matchesShortcut(e, sc.closeTab)) {
      e.preventDefault();
      const leaf = workspaceStore.activeLeaf;
      if (leaf && workspaceStore.activeTab) {
        workspaceStore.closeTab(leaf.id, workspaceStore.activeTab.id);
      }
      return;
    }

    if (!themeStore.isMobile) {
      if (matchesShortcut(e, sc.splitRight)) {
        e.preventDefault();
        workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, "row");
        return;
      }
      if (matchesShortcut(e, sc.splitDown)) {
        e.preventDefault();
        workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, "col");
        return;
      }
      if (matchesShortcut(e, sc.zoomTile)) {
        e.preventDefault();
        workspaceStore.toggleZoomLeaf();
        return;
      }
      if (e.altKey && !e.ctrlKey && !e.metaKey) {
        if (["1", "2", "3", "4"].includes(e.key)) {
          e.preventDefault();
          workspaceStore.switchWorkspace(Number(e.key) - 1);
        } else if (e.key === "ArrowRight" || e.key === "ArrowDown") {
          e.preventDefault();
          workspaceStore.cycleFocus(1);
        } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
          e.preventDefault();
          workspaceStore.cycleFocus(-1);
        }
      }
    }
  }

  onMount(() => {
    themeStore.persistAndApply();
    void refreshEngine();
    void themeStore.hydrateFromPortableConfig();
    void workspaceStore.hydrateFromPortableConfig();

    let unlistenTrayAction: (() => void) | null = null;
    let unlistenTraySnap: (() => void) | null = null;
    void listen<string>("ark://tray-action", (ev) => {
      if (ev.payload === "omnibar") {
        omnibarOpen = true;
      } else if (ev.payload === "quick_capture") {
        quickCaptureOpen = true;
      } else if (ev.payload === "new_note") {
        workspaceStore.openView("vault");
      } else if (ev.payload === "library") {
        workspaceStore.openView("library");
      }
    })
      .then((fn) => (unlistenTrayAction = fn))
      .catch(() => {});

    // Adaptive non-blocking background full-text indexer with reusable writer batching
    // (auto-pauses in Eco mode, when manually paused, when tab hidden, or when done).
    let bgDisposed = false;
    let bgTimer: ReturnType<typeof setTimeout> | null = null;
    let bgBatchesSinceSnap = 0;

    const scheduleBgTick = (delayMs: number) => {
      if (bgDisposed) return;
      if (bgTimer) clearTimeout(bgTimer);
      bgTimer = setTimeout(() => {
        void runBgTick();
      }, delayMs);
    };

    const runBgTick = async () => {
      if (bgDisposed) return;
      if (
        bgIndexPaused ||
        document.hidden ||
        !snapshot?.budget_report.background_jobs_allowed ||
        snapshot?.resource_mode === "eco"
      ) {
        scheduleBgTick(1500);
        return;
      }
      try {
        const prog = await invoke<IndexProgress | null>("step_background_indexing");
        if (bgDisposed) return;
        if (!prog) {
          bgIndexProgress = null;
          scheduleBgTick(4000);
          return;
        }
        bgIndexProgress = prog.state === "ready" ? null : prog;
        bgBatchesSinceSnap += 1;
        if (prog.state === "ready" || bgBatchesSinceSnap >= 4) {
          bgBatchesSinceSnap = 0;
          void invoke<EngineSnapshot>("get_engine_snapshot")
            .then((s) => (snapshot = s))
            .catch(() => {});
        }
        scheduleBgTick(snapshot?.resource_mode === "performance" ? 120 : 400);
      } catch {
        scheduleBgTick(2500);
      }
    };

    scheduleBgTick(1200);

    void listen<EngineSnapshot>("ark://tray-snapshot", (ev) => {
      snapshot = ev.payload;
    })
      .then((fn) => (unlistenTraySnap = fn))
      .catch(() => {});

    const splashTimer = showSplash
      ? setTimeout(() => {
          showSplash = false;
        }, 1650)
      : null;

    const syncVisibility = () => {
      const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ?? false;
      const lifecycle = document.hidden ? "background" : "foreground";
      const formFactor = themeStore.isMobile ? "phone" : null;
      void invoke<EngineSnapshot>("update_mobile_runtime_state", {
        formFactor,
        lifecycle,
        thermal: "nominal",
        prefersReducedMotion: reduced,
      })
        .then((snap) => (snapshot = snap))
        .catch(() => {});
    };

    // Ensure every <input>, <select>, and <textarea> always carries a unique `name` attribute
    let fieldSeq = 0;
    const tagElement = (el: HTMLElement) => {
      if (!el.hasAttribute("name") && !el.hasAttribute("id")) {
        fieldSeq += 1;
        el.setAttribute("name", `ark-field-${fieldSeq}`);
      }
    };
    const scanContainer = (root: ParentNode) => {
      if (root instanceof HTMLElement && /^(INPUT|SELECT|TEXTAREA)$/.test(root.tagName)) {
        tagElement(root);
      }
      root.querySelectorAll<HTMLElement>("input, select, textarea").forEach(tagElement);
    };
    scanContainer(document.body);
    const pendingRoots = new Set<HTMLElement>();
    let scanTimer: ReturnType<typeof setTimeout> | null = null;
    const flushPending = () => {
      scanTimer = null;
      for (const node of pendingRoots) {
        if (node.isConnected) scanContainer(node);
      }
      pendingRoots.clear();
    };
    const formObserver = new MutationObserver((mutations) => {
      for (const m of mutations) {
        for (const added of m.addedNodes) {
          if (added instanceof HTMLElement) {
            pendingRoots.add(added);
          }
        }
      }
      if (pendingRoots.size > 0 && scanTimer === null) {
        scanTimer = setTimeout(flushPending, 200);
      }
    });
    formObserver.observe(document.body, { childList: true, subtree: true });

    document.addEventListener("visibilitychange", syncVisibility);
    window.addEventListener("keydown", handleGlobalShortcuts);
    return () => {
      bgDisposed = true;
      if (bgTimer) clearTimeout(bgTimer);
      if (splashTimer) clearTimeout(splashTimer);
      if (scanTimer) clearTimeout(scanTimer);
      if (unlistenTrayAction) unlistenTrayAction();
      if (unlistenTraySnap) unlistenTraySnap();
      formObserver.disconnect();
      document.removeEventListener("visibilitychange", syncVisibility);
      window.removeEventListener("keydown", handleGlobalShortcuts);
    };
  });
</script>

<div class={["ark-window", themeStore.isMobile && "is-mobile"]}>
  {#if !workspaceStore.zenMode}
    <Waybar
      {snapshot}
      {hardware}
      {bgIndexProgress}
      {bgIndexPaused}
      {motionTier}
      onOpenOmnibar={() => (omnibarOpen = true)}
      onOpenQuickCapture={() => (quickCaptureOpen = true)}
      onChangeResourceMode={setResourceMode}
      onToggleBgIndexPause={() => void toggleBgIndexPause()}
    />
  {/if}

  {#if !themeStore.isMobile && themeStore.config.dockPosition === "top"}
    <NavDock
      {motionTier}
      dueCardCount={snapshot?.flashcard_due_count ?? 0}
      {snapshot}
      onChangeResourceMode={setResourceMode}
    />
  {/if}

  <div class="ark-body">
    {#if !themeStore.isMobile && themeStore.config.dockPosition === "left"}
      <NavDock
        {motionTier}
        dueCardCount={snapshot?.flashcard_due_count ?? 0}
        {snapshot}
        onChangeResourceMode={setResourceMode}
      />
    {/if}

    <main
      class="tiling-canvas"
      style="padding: {workspaceStore.zenMode || themeStore.isMobile ? '0px' : 'var(--ark-gap)'};"
    >
      <TileTree
        node={visibleTree}
        isMultiTile={!themeStore.isMobile && leavesCount > 1}
        {snapshot}
        {hardware}
        {packages}
        {notes}
        {motionTier}
        onOpenOmnibar={() => (omnibarOpen = true)}
        onOpenQuickCapture={() => (quickCaptureOpen = true)}
        onSetResourceMode={setResourceMode}
        onRefreshEngine={refreshEngine}
      />
    </main>
  </div>

  {#if themeStore.isMobile || themeStore.config.dockPosition === "bottom"}
    <NavDock
      {motionTier}
      dueCardCount={snapshot?.flashcard_due_count ?? 0}
      {snapshot}
      onChangeResourceMode={setResourceMode}
    />
  {/if}

  {#if !themeStore.isMobile}
    <FloatingWindowLayer
      {snapshot}
      {hardware}
      {packages}
      {notes}
      {motionTier}
      onOpenOmnibar={() => (omnibarOpen = true)}
      onSetResourceMode={setResourceMode}
      onRefreshEngine={refreshEngine}
    />
  {/if}

  {#if workspaceStore.pointerDrag && !themeStore.isMobile}
    <div
      class="tab-drag-ghost"
      style="left: {workspaceStore.pointerDrag.clientX + 12}px; top: {workspaceStore.pointerDrag.clientY + 12}px;"
    >
      <ArkIcon name={workspaceStore.pointerDrag.icon} size={13} motionTier="off" />
      <span>{workspaceStore.pointerDrag.title}</span>
    </div>
  {/if}

  <CommandPalette
    open={omnibarOpen}
    {motionTier}
    onClose={() => (omnibarOpen = false)}
    onOpenQuickCapture={() => {
      omnibarOpen = false;
      quickCaptureOpen = true;
    }}
    onSetResourceMode={setResourceMode}
    onRefreshEngine={() => void refreshEngine()}
  />

  <QuickCaptureModal
    open={quickCaptureOpen}
    {motionTier}
    onClose={() => (quickCaptureOpen = false)}
    onSaved={refreshEngine}
  />

  <ContextMenu
    {motionTier}
    onOpenOmnibar={() => (omnibarOpen = true)}
    onOpenQuickCapture={() => (quickCaptureOpen = true)}
    onRefreshEngine={refreshEngine}
  />

  {#if showSplash && motionTier !== "off"}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="boot-splash" onclick={() => (showSplash = false)}>
      <ArkLottie
        name="special-ark-splash"
        size={180}
        loop={false}
        {motionTier}
        onComplete={() => (showSplash = false)}
      />
      <span class="splash-cap">ARK · Preserve. Connect. Explore.</span>
    </div>
  {/if}
</div>

<style>
  .ark-window {
    width: 100%;
    height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
    background: var(--ark-bg);
  }
  .ark-body {
    flex: 1;
    min-height: 0;
    display: flex;
    overflow: hidden;
  }
  .tiling-canvas {
    flex: 1;
    min-width: 0;
    min-height: 0;
    display: flex;
    overflow: hidden;
  }
  .tab-drag-ghost {
    position: fixed;
    z-index: 9999;
    pointer-events: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 11px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-card);
    color: var(--ark-ink);
    border: 1.5px solid var(--ark-accent);
    box-shadow: 0 12px 28px rgba(0, 0, 0, 0.32);
    font-size: 12px;
    font-weight: 650;
    max-width: 240px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .boot-splash {
    position: fixed;
    inset: 0;
    z-index: 10000;
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 10px;
    background: color-mix(in srgb, var(--ark-bg) 96%, transparent);
    backdrop-filter: blur(8px);
    cursor: pointer;
  }
  .splash-cap {
    font-size: 12.5px;
    letter-spacing: 0.14em;
    text-transform: uppercase;
    color: var(--ark-ink-muted);
    font-weight: 650;
  }
</style>
