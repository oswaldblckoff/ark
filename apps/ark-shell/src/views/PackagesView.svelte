<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    EngineSnapshot,
    HardwareTelemetry,
    InstallationPlan,
    InstalledPackageRecord,
    MotionTier,
    OptionalModuleId,
    OverlayPackageManifest,
    ResourceMode,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    snapshot: EngineSnapshot | null;
    hardware: HardwareTelemetry | null;
    installed: InstalledPackageRecord[];
    motionTier: MotionTier;
    onSetResourceMode: (mode: ResourceMode) => void;
    onRefreshEngine: () => Promise<void>;
  }

  let {
    snapshot,
    hardware,
    installed,
    motionTier,
    onSetResourceMode,
    onRefreshEngine,
  }: Props = $props();

  type StoreTab = "all" | "starters" | "maps" | "encyclopedia" | "tech";
  let activeTab = $state<StoreTab>("all");

  let catalog = $state<OverlayPackageManifest[]>([]);
  let selectedPkgs = $state<string[]>(["ark:pkg:kiwix.alpinelinux.en"]);
  let selectedMods = $state<OptionalModuleId[]>([
    "full_text_search",
    "personal_vault",
    "learn_flashcards",
  ]);
  let customLimitGib = $state<number>(32);
  let plan = $state<InstallationPlan | null>(null);
  let installingId = $state<string | null>(null);

  let customMirrorPkg = $state("ark:pkg:kiwix.alpinelinux.en");
  let customMirrorUrl = $state("");
  let status = $state<string | null>(null);
  let isError = $state(false);

  const installedIdSet = $derived(new Set(installed.map((p) => p.id)));

  const filteredCatalog = $derived.by(() => {
    if (activeTab === "all") return catalog;
    if (activeTab === "starters") return catalog.filter((c) => c.download_bytes <= 50 * 1024 ** 2);
    if (activeTab === "maps") return catalog.filter((c) => c.format === "pmtiles" || c.category === "maps");
    if (activeTab === "encyclopedia") return catalog.filter((c) => c.category === "encyclopedia");
    return catalog.filter((c) => c.category === "computing" || c.category === "engineering");
  });

  function fmt(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.round(b / 1024)} KiB`;
  }

  function iconForFormat(fmtStr: string): string {
    if (fmtStr === "pmtiles") return "map-layers";
    if (fmtStr === "zim") return "src-wiki";
    if (fmtStr === "epub") return "src-book";
    if (fmtStr === "pdf") return "src-pdf";
    return "nav-packages";
  }

  async function loadCatalogAndPlan() {
    try {
      catalog = await invoke<OverlayPackageManifest[]>("get_seed_catalog");
      if (catalog.length > 0 && !catalog.some((c) => c.package_id === customMirrorPkg)) {
        customMirrorPkg = catalog[0].package_id;
      }
      await recomputePlan();
    } catch (err) {
      isError = true;
      status = String(err);
    }
  }

  async function recomputePlan() {
    try {
      plan = await invoke<InstallationPlan>("preview_resource_plan", {
        packageIds: selectedPkgs,
        modules: selectedMods,
        buildIndexes: selectedMods.includes("full_text_search"),
      });
    } catch (err) {
      isError = true;
      status = String(err);
    }
  }

  async function applyBudgetSlider() {
    const storageLimitBytes = Math.round(customLimitGib * 1024 ** 3);
    const stagingLimitBytes = Math.max(Math.round(storageLimitBytes * 0.35), 256 * 1024 ** 2);
    const ramCeilingBytes = customLimitGib <= 4 ? 128 * 1024 ** 2 : 512 * 1024 ** 2;
    try {
      await invoke("set_custom_budget_limits", {
        storageLimitBytes,
        stagingLimitBytes,
        ramCeilingBytes,
      });
      await onRefreshEngine();
      await recomputePlan();
    } catch (err) {
      isError = true;
      status = String(err);
    }
  }

  async function installPackage(manifest: OverlayPackageManifest) {
    installingId = manifest.package_id;
    isError = false;
    status = `Downloading "${manifest.name}" (${fmt(manifest.download_bytes)}) with automatic mirror failover & SHA-256 verification…`;
    try {
      await invoke("install_overlay_package", {
        packageId: manifest.package_id,
        manifest,
      });
      await onRefreshEngine();
      status =
        manifest.format === "pmtiles"
          ? `Downloaded & mounted map "${manifest.name}". Open Atlas & Maps to explore!`
          : `Installed, verified, and indexed "${manifest.name}". Ready in Library!`;
    } catch (err) {
      isError = true;
      status = `Download failed: ${String(err)}`;
    } finally {
      installingId = null;
    }
  }

  async function removeInstalled(packageId: string) {
    try {
      await invoke("remove_installed_package", { packageId });
      await onRefreshEngine();
      isError = false;
      status = `Removed ${packageId}`;
    } catch (err) {
      isError = true;
      status = String(err);
    }
  }

  async function addMirror() {
    if (!customMirrorUrl.trim()) return;
    try {
      await invoke("add_custom_package_mirror", {
        packageId: customMirrorPkg,
        url: customMirrorUrl.trim(),
        region: "custom",
      });
      customMirrorUrl = "";
      await loadCatalogAndPlan();
      isError = false;
      status = "Saved custom mirror URL to local SQLite registry.";
    } catch (err) {
      isError = true;
      status = String(err);
    }
  }

  $effect(() => {
    void loadCatalogAndPlan();
  });
</script>

<div class="store-page">
  <header class="store-hero">
    <div>
      <h2>Knowledge Catalog &amp; Downloads</h2>
      <p>Pick ready-made offline encyclopaedias, developer manuals, and vector maps. Every download is SHA-256 verified and stored in your workspace folder.</p>
    </div>
    {#if hardware}
      <div class="disk-pill ark-mono">
        <ArkIcon name="res-disk" size={14} {motionTier} />
        Free Disk: <b>{fmt(hardware.free_disk_bytes)}</b>
      </div>
    {/if}
  </header>

  {#if status}
    <div class={["status-banner", isError && "err"]}>{status}</div>
  {/if}

  <nav class="cat-tabs" aria-label="Catalog Categories">
    {#each [
      { id: "all", label: `All (${catalog.length})` },
      { id: "starters", label: "Quick Starters (<50 MB)" },
      { id: "maps", label: "Offline Maps" },
      { id: "encyclopedia", label: "Encyclopaedias" },
      { id: "tech", label: "Tech & Repair" },
    ] as t}
      <button
        type="button"
        class={["cat-tab", activeTab === t.id && "active"]}
        onclick={() => (activeTab = t.id as StoreTab)}
      >
        {t.label}
      </button>
    {/each}
  </nav>

  <div class="store-grid">
    {#each filteredCatalog as item}
      <article class="pkg-card">
        <div class="pkg-top">
          <div class="pkg-icon">
            <ArkIcon name={iconForFormat(item.format)} size={20} {motionTier} />
          </div>
          <div class="pkg-badges">
            <span class="badge ark-mono">{item.format.toUpperCase()}</span>
            <span class="badge ark-mono">{item.languages.join(", ").toUpperCase()}</span>
            {#if item.download_bytes <= 15 * 1024 ** 2}
              <span class="badge fast-badge">FAST</span>
            {/if}
          </div>
        </div>

        <div class="pkg-body">
          <strong>{item.name}</strong>
          <p>{item.description}</p>
        </div>

        <div class="pkg-meta ark-mono">
          <span>{fmt(item.download_bytes)}</span>
          <span>·</span>
          <span>{item.mirrors.length} mirror(s)</span>
          <span>·</span>
          <span>{item.license_spdx}</span>
        </div>

        <div class="pkg-actions">
          {#if installedIdSet.has(item.package_id)}
            <button
              type="button"
              class="ark-btn installed-btn"
              style="flex:1;justify-content:center"
              onclick={() =>
                workspaceStore.openView(item.format === "pmtiles" ? "atlas" : "library")}
            >
              Installed ✓ · {item.format === "pmtiles" ? "Open Map" : "Open Library"}
            </button>
          {:else}
            <button
              type="button"
              class="ark-btn-primary"
              style="flex:1;justify-content:center"
              disabled={installingId !== null}
              onclick={() => installPackage(item)}
            >
              <ArkIcon name="act-download" size={14} {motionTier} />
              {installingId === item.package_id ? "Downloading…" : `Download (${fmt(item.download_bytes)})`}
            </button>
          {/if}
        </div>
      </article>
    {/each}
  </div>

  {#if installed.length > 0}
    <section class="card">
      <strong>Installed on This Computer ({installed.length})</strong>
      <div class="inst-list">
        {#each installed as pkg}
          <div class="inst-row">
            <ArkIcon name={iconForFormat(pkg.format)} size={16} {motionTier} />
            <div style="flex:1;min-width:0">
              <strong>{pkg.display_name}</strong>
              <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
                {" "}· {pkg.format.toUpperCase()} · {fmt(pkg.archive_bytes)}
              </span>
            </div>
            {#if pkg.id !== "ark:pkg:user.vault"}
              <button
                type="button"
                class="ark-btn"
                style="padding:4px 8px;color:var(--ark-danger)"
                title="Remove Package"
                onclick={() => removeInstalled(pkg.id)}
              >
                <ArkIcon name="ui-trash" size={13} {motionTier} />
                Remove
              </button>
            {/if}
          </div>
        {/each}
      </div>
    </section>
  {/if}

  <details class="card advanced-drawer">
    <summary>Advanced: Storage Budget Limits &amp; Custom Mirrors</summary>
    <div class="adv-body">
      <div class="preset-row">
        {#each [
          { id: "eco", label: "Eco (128M RAM)" },
          { id: "balanced", label: "Balanced (384M RAM)" },
          { id: "performance", label: "Performance (1G RAM)" },
        ] as p}
          <button
            type="button"
            class={["ark-btn", snapshot?.resource_mode === p.id && "active"]}
            onclick={() => {
              onSetResourceMode(p.id as ResourceMode);
              setTimeout(() => void recomputePlan(), 60);
            }}
          >
            {p.label}
          </button>
        {/each}

        <label class="slider-lbl">
          Budget Ceiling: <b>{customLimitGib} GiB</b>
          <input
            name="pkg-budget-ceiling-gib"
            type="range"
            min="1"
            max="256"
            bind:value={customLimitGib}
            onchange={applyBudgetSlider}
          />
        </label>
      </div>

      {#if plan}
        <div class="meters">
          {#each [
            { label: "Persistent Disk", m: plan.budget_report.storage },
            { label: "Peak Staging", m: plan.budget_report.staging },
            { label: "Active Module RAM", m: plan.budget_report.ram },
          ] as row}
            <div class="meter-item">
              <div class="meter-top">
                <span>{row.label}</span>
                <span class="ark-mono">{fmt(row.m.used_bytes)} / {fmt(row.m.limit_bytes)}</span>
              </div>
              <div class="track">
                <div
                  class={["fill", !row.m.within_budget && "over"]}
                  style="width: {Math.min(100, row.m.utilization_permille / 10)}%"
                ></div>
              </div>
            </div>
          {/each}
        </div>
      {/if}

      <div class="mirror-add">
        <select name="custom-mirror-package" bind:value={customMirrorPkg}>
          {#each catalog as c}
            <option value={c.package_id}>{c.name}</option>
          {/each}
        </select>
        <input
          name="custom-mirror-url"
          bind:value={customMirrorUrl}
          placeholder="Add custom https:// or file:/// USB mirror URL…"
          style="flex:1"
        />
        <button type="button" class="ark-btn" onclick={addMirror}>
          <ArkIcon name="ui-plus" size={14} {motionTier} />
          Add Mirror
        </button>
      </div>
    </div>
  </details>
</div>

<style>
  .store-page {
    height: 100%;
    overflow-y: auto;
    padding: 18px 22px 32px;
    display: grid;
    gap: 14px;
    align-content: start;
  }
  .store-hero {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
    flex-wrap: wrap;
  }
  .store-hero h2 {
    margin: 0;
    font-size: 19px;
    letter-spacing: -0.01em;
  }
  .store-hero p {
    margin: 3px 0 0;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
    max-width: 680px;
  }
  .disk-pill {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 11px;
    border-radius: 99px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    font-size: 11.5px;
  }
  .status-banner {
    padding: 10px 14px;
    border-radius: var(--ark-radius-sm);
    background: color-mix(in srgb, var(--ark-ok) 15%, var(--ark-bg-elev));
    border: 1px solid var(--ark-ok);
    font-size: 12.5px;
    font-weight: 550;
  }
  .status-banner.err {
    background: color-mix(in srgb, var(--ark-danger) 14%, var(--ark-bg-elev));
    border-color: var(--ark-danger);
    color: var(--ark-danger);
  }
  .cat-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .cat-tab {
    padding: 6px 13px;
    font-size: 12.5px;
    border-radius: 99px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    color: var(--ark-ink-muted);
  }
  .cat-tab.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
  .store-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(275px, 1fr));
    gap: 12px;
  }
  .pkg-card {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .pkg-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .pkg-icon {
    width: 38px;
    height: 38px;
    border-radius: 9px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    display: grid;
    place-items: center;
  }
  .pkg-badges {
    display: flex;
    gap: 4px;
  }
  .badge {
    font-size: 10px;
    padding: 2px 6px;
    border-radius: 5px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    color: var(--ark-ink-muted);
  }
  .fast-badge {
    color: var(--ark-ok);
    border-color: var(--ark-ok);
    font-weight: 700;
  }
  .pkg-body {
    flex: 1;
  }
  .pkg-body strong {
    font-size: 14px;
    display: block;
    line-height: 1.3;
  }
  .pkg-body p {
    margin: 5px 0 0;
    font-size: 12px;
    color: var(--ark-ink-muted);
    line-height: 1.45;
  }
  .pkg-meta {
    display: flex;
    gap: 6px;
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .pkg-actions {
    display: flex;
  }
  .installed-btn {
    border-color: var(--ark-ok);
    color: var(--ark-ok);
    font-weight: 600;
  }
  .card {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px 16px;
    display: grid;
    gap: 10px;
  }
  .inst-list {
    display: grid;
    gap: 6px;
  }
  .inst-row {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 8px 11px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .advanced-drawer summary {
    cursor: pointer;
    font-weight: 600;
    font-size: 13px;
    user-select: none;
  }
  .adv-body {
    display: grid;
    gap: 12px;
    margin-top: 10px;
  }
  .preset-row,
  .mirror-add {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .preset-row .active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
  }
  .slider-lbl {
    margin-left: auto;
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
  }
  .meters {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
    gap: 10px;
  }
  .meter-item {
    display: grid;
    gap: 4px;
    font-size: 12px;
  }
  .meter-top {
    display: flex;
    justify-content: space-between;
  }
  .track {
    height: 9px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: 99px;
    overflow: hidden;
  }
  .fill {
    height: 100%;
    background: var(--ark-ok);
  }
  .fill.over {
    background: var(--ark-danger);
  }
</style>
