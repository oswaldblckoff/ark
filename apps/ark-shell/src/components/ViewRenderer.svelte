<script lang="ts">
  import type {
    EngineSnapshot,
    HardwareTelemetry,
    InstalledPackageRecord,
    MotionTier,
    ResourceMode,
    SavedNoteSummary,
    TileTab,
  } from "../lib/types";
  import BridgeView from "../views/BridgeView.svelte";
  import LibraryView from "../views/LibraryView.svelte";
  import ReaderView from "../views/ReaderView.svelte";
  import MapsView from "../views/MapsView.svelte";
  import VaultView from "../views/VaultView.svelte";
  import LearnView from "../views/LearnView.svelte";
  import ToolboxView from "../views/ToolboxView.svelte";
  import PackagesView from "../views/PackagesView.svelte";
  import PorterView from "../views/PorterView.svelte";
  import ConsoleView from "../views/ConsoleView.svelte";
  import SettingsView from "../views/SettingsView.svelte";

  interface Props {
    tab: TileTab;
    isFloating?: boolean;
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
    tab,
    isFloating = false,
    snapshot,
    hardware,
    packages,
    notes,
    motionTier,
    onOpenOmnibar,
    onSetResourceMode,
    onRefreshEngine,
  }: Props = $props();
</script>

{#if tab.kind === "bridge"}
  <BridgeView {snapshot} {notes} {motionTier} {onOpenOmnibar} />
{:else if tab.kind === "library"}
  <LibraryView
    {packages}
    initialSubTab={tab.subTab}
    initialQuery={tab.initialQuery}
    {motionTier}
    {onRefreshEngine}
  />
{:else if tab.kind === "reader"}
  <ReaderView {tab} {motionTier} {onRefreshEngine} />
{:else if tab.kind === "atlas"}
  <MapsView {motionTier} {onRefreshEngine} />
{:else if tab.kind === "vault"}
  <VaultView initialNotePath={tab.notePath} {notes} {motionTier} {onRefreshEngine} />
{:else if tab.kind === "learn"}
  <LearnView {motionTier} {onRefreshEngine} />
{:else if tab.kind === "toolbox"}
  <ToolboxView initialMiniTool={tab.miniTool} {isFloating} {motionTier} />
{:else if tab.kind === "packages"}
  <PackagesView
    {snapshot}
    {hardware}
    installed={packages}
    {motionTier}
    {onSetResourceMode}
    {onRefreshEngine}
  />
{:else if tab.kind === "porter"}
  <PorterView installed={packages} {hardware} {motionTier} {onRefreshEngine} />
{:else if tab.kind === "console"}
  <ConsoleView {snapshot} {hardware} {packages} {notes} {motionTier} {onSetResourceMode} />
{:else if tab.kind === "settings"}
  <SettingsView {snapshot} {motionTier} {onSetResourceMode} {onRefreshEngine} />
{/if}
