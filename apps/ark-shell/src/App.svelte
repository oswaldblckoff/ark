<script lang="ts">
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { themeStore } from "./lib/theme.svelte";
  import { collectLeaves, workspaceStore } from "./lib/workspace.svelte";
  import type {
    EngineSnapshot,
    HardwareTelemetry,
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
  import ArkIcon from "./components/ArkIcon.svelte";
  import ArkLottie from "./components/ArkLottie.svelte";

  let snapshot = $state<EngineSnapshot | null>(null);
  let hardware = $state<HardwareTelemetry | null>(null);
  let packages = $state<InstalledPackageRecord[]>([]);
  let notes = $state<SavedNoteSummary[]>([]);
  let omnibarOpen = $state(false);
  let showSplash = $state(themeStore.config.showSplashOnBoot);

  const motionTier = $derived<MotionTier>(snapshot?.motion_tier ?? "essential");
  const leavesCount = $derived(collectLeaves(workspaceStore.currentDesktop.root).length);
  const visibleTree = $derived.by<TileNode>(() => {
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

  function handleGlobalShortcuts(e: KeyboardEvent) {
    const key = e.key.toLowerCase();
    if ((e.ctrlKey || e.metaKey) && (key === "k" || key === "p")) {
      e.preventDefault();
      omnibarOpen = !omnibarOpen;
      return;
    }
    if (e.key === "F11") {
      e.preventDefault();
      workspaceStore.zenMode = !workspaceStore.zenMode;
      return;
    }
    if (e.altKey) {
      if (["1", "2", "3", "4"].includes(e.key)) {
        e.preventDefault();
        workspaceStore.switchWorkspace(Number(e.key) - 1);
      } else if (e.key === "\\") {
        e.preventDefault();
        workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, "row");
      } else if (e.key === "-") {
        e.preventDefault();
        workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, "col");
      } else if (key === "f") {
        e.preventDefault();
        workspaceStore.toggleZoomLeaf();
      } else if (key === "w") {
        e.preventDefault();
        const leaf = workspaceStore.activeLeaf;
        if (leaf && workspaceStore.activeTab) {
          workspaceStore.closeTab(leaf.id, workspaceStore.activeTab.id);
        }
      } else if (e.key === "ArrowRight" || e.key === "ArrowDown") {
        e.preventDefault();
        workspaceStore.cycleFocus(1);
      } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
        e.preventDefault();
        workspaceStore.cycleFocus(-1);
      }
    }
  }

  onMount(() => {
    themeStore.persistAndApply();
    void refreshEngine();
    void themeStore.hydrateFromPortableConfig();
    void workspaceStore.hydrateFromPortableConfig();

    const splashTimer = showSplash
      ? setTimeout(() => {
          showSplash = false;
        }, 1650)
      : null;

    const syncVisibility = () => {
      const reduced = window.matchMedia?.("(prefers-reduced-motion: reduce)")?.matches ?? false;
      const lifecycle = document.hidden ? "background" : "foreground";
      void invoke<EngineSnapshot>("update_mobile_runtime_state", {
        formFactor: null,
        lifecycle,
        thermal: "nominal",
        prefersReducedMotion: reduced,
      })
        .then((snap) => (snapshot = snap))
        .catch(() => {});
    };

    // Ensure every <input>, <select>, and <textarea> always carries a unique `name` attribute
    // without re-scanning the entire DOM tree on every keystroke/animation mutation.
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
      if (splashTimer) clearTimeout(splashTimer);
      if (scanTimer) clearTimeout(scanTimer);
      formObserver.disconnect();
      document.removeEventListener("visibilitychange", syncVisibility);
      window.removeEventListener("keydown", handleGlobalShortcuts);
    };
  });
</script>

<div class="ark-window">
  {#if !workspaceStore.zenMode}
    <Waybar
      {snapshot}
      {hardware}
      {motionTier}
      onOpenOmnibar={() => (omnibarOpen = true)}
      onChangeResourceMode={setResourceMode}
    />
  {/if}

  {#if themeStore.config.dockPosition === "top"}
    <NavDock {motionTier} dueCardCount={snapshot?.flashcard_due_count ?? 0} />
  {/if}

  <div class="ark-body">
    {#if themeStore.config.dockPosition === "left"}
      <NavDock {motionTier} dueCardCount={snapshot?.flashcard_due_count ?? 0} />
    {/if}

    <main
      class="tiling-canvas"
      style="padding: {workspaceStore.zenMode ? '0px' : 'var(--ark-gap)'};"
    >
      <TileTree
        node={visibleTree}
        isMultiTile={leavesCount > 1}
        {snapshot}
        {hardware}
        {packages}
        {notes}
        {motionTier}
        onOpenOmnibar={() => (omnibarOpen = true)}
        onSetResourceMode={setResourceMode}
        onRefreshEngine={refreshEngine}
      />
    </main>
  </div>

  {#if themeStore.config.dockPosition === "bottom"}
    <NavDock {motionTier} dueCardCount={snapshot?.flashcard_due_count ?? 0} />
  {/if}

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

  {#if workspaceStore.pointerDrag}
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
    onSetResourceMode={setResourceMode}
    onRefreshEngine={() => void refreshEngine()}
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
