<script lang="ts">
  import type { Component } from "svelte";
  import type {
    EngineSnapshot,
    HardwareTelemetry,
    InstalledPackageRecord,
    MotionTier,
    ResourceMode,
    SavedNoteSummary,
    TileTab,
    ViewKind,
  } from "../lib/types";
  import BridgeView from "../views/BridgeView.svelte";

  interface Props {
    tab: TileTab;
    isFloating?: boolean;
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
    tab,
    isFloating = false,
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

  // Dynamic code-splitting loaders so cold startup only parses BridgeView + shell chrome!
  // eslint-disable-next-line @typescript-eslint/no-explicit-any
  type AnyComponent = Component<any>;
  const COMPONENT_CACHE = new Map<ViewKind, AnyComponent>();

  const VIEW_LOADERS: Record<Exclude<ViewKind, "bridge">, () => Promise<{ default: AnyComponent }>> = {
    library: () => import("../views/LibraryView.svelte"),
    reader: () => import("../views/ReaderView.svelte"),
    atlas: () => import("../views/MapsView.svelte"),
    vault: () => import("../views/VaultView.svelte"),
    learn: () => import("../views/LearnView.svelte"),
    toolbox: () => import("../views/ToolboxView.svelte"),
    packages: () => import("../views/PackagesView.svelte"),
    porter: () => import("../views/PorterView.svelte"),
    console: () => import("../views/ConsoleView.svelte"),
    settings: () => import("../views/SettingsView.svelte"),
  };

  let LoadedView = $state<AnyComponent | null>(null);
  let loadedForKind = $state<ViewKind>("bridge");

  $effect(() => {
    const kind = tab.kind;
    if (kind === "bridge") {
      LoadedView = null;
      loadedForKind = "bridge";
      return;
    }
    const cached = COMPONENT_CACHE.get(kind);
    if (cached) {
      LoadedView = cached;
      loadedForKind = kind;
      return;
    }
    let cancelled = false;
    void VIEW_LOADERS[kind]().then((mod) => {
      COMPONENT_CACHE.set(kind, mod.default);
      if (!cancelled) {
        LoadedView = mod.default;
        loadedForKind = kind;
      }
    });
    return () => {
      cancelled = true;
    };
  });
</script>

{#if tab.kind === "bridge"}
  <BridgeView
    {snapshot}
    {notes}
    {motionTier}
    {onOpenOmnibar}
    {onOpenQuickCapture}
  />
{:else if LoadedView && loadedForKind === tab.kind}
  {#if tab.kind === "library"}
    <LoadedView
      {packages}
      initialSubTab={tab.subTab}
      initialQuery={tab.initialQuery}
      {motionTier}
      {onRefreshEngine}
    />
  {:else if tab.kind === "reader"}
    <LoadedView {tab} {motionTier} {onRefreshEngine} />
  {:else if tab.kind === "atlas"}
    <LoadedView {motionTier} {onRefreshEngine} />
  {:else if tab.kind === "vault"}
    <LoadedView initialNotePath={tab.notePath} {notes} {motionTier} {onRefreshEngine} />
  {:else if tab.kind === "learn"}
    <LoadedView {motionTier} {onRefreshEngine} />
  {:else if tab.kind === "toolbox"}
    <LoadedView initialMiniTool={tab.miniTool} {isFloating} {motionTier} />
  {:else if tab.kind === "packages"}
    <LoadedView
      {snapshot}
      {hardware}
      installed={packages}
      {motionTier}
      {onSetResourceMode}
      {onRefreshEngine}
    />
  {:else if tab.kind === "porter"}
    <LoadedView installed={packages} {hardware} {motionTier} {onRefreshEngine} />
  {:else if tab.kind === "console"}
    <LoadedView {snapshot} {hardware} {packages} {notes} {motionTier} {onSetResourceMode} />
  {:else if tab.kind === "settings"}
    <LoadedView {snapshot} {motionTier} {onSetResourceMode} {onRefreshEngine} />
  {/if}
{:else}
  <div class="lazy-loading">Loading module…</div>
{/if}

<style>
  .lazy-loading {
    height: 100%;
    display: grid;
    place-items: center;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
  }
</style>
