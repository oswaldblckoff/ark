<script lang="ts">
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

  let snapshot = $state<EngineSnapshot | null>(null);
  let hardware = $state<HardwareTelemetry | null>(null);
  let packages = $state<InstalledPackageRecord[]>([]);
  let notes = $state<SavedNoteSummary[]>([]);
  let omnibarOpen = $state(false);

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
      snapshot = await invoke<EngineSnapshot>("get_engine_snapshot");
      hardware = await invoke<HardwareTelemetry>("get_hardware_telemetry");
      packages = await invoke<InstalledPackageRecord[]>("list_installed_packages");
      notes = await invoke<SavedNoteSummary[]>("list_vault_notes");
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
    if ((e.ctrlKey || e.metaKey) && key === "k") {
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

  $effect(() => {
    themeStore.persistAndApply();
    void refreshEngine();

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

    document.addEventListener("visibilitychange", syncVisibility);
    window.addEventListener("keydown", handleGlobalShortcuts);
    return () => {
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

  <CommandPalette
    open={omnibarOpen}
    {motionTier}
    onClose={() => (omnibarOpen = false)}
    onSetResourceMode={setResourceMode}
    onRefreshEngine={() => void refreshEngine()}
  />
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
</style>
