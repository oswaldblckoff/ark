<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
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

  const MODULES: { id: OptionalModuleId; label: string }[] = [
    { id: "full_text_search", label: "Hybrid Full-Text Search (Tantivy)" },
    { id: "knowledge_graph", label: "Knowledge Graph & Discovery" },
    { id: "offline_maps", label: "Vector Offline Maps (PMTiles)" },
    { id: "personal_vault", label: "Personal Vault & Web Clipper" },
    { id: "learn_flashcards", label: "ARK Learn (FSRS & Courses)" },
    { id: "offline_toolbox", label: "ARK Offline Toolbox" },
  ];

  let catalog = $state<OverlayPackageManifest[]>([]);
  let selectedPkgs = $state<string[]>(["ark:pkg:kiwix.devdocs.all"]);
  let selectedMods = $state<OptionalModuleId[]>(["full_text_search", "personal_vault", "learn_flashcards"]);
  let customLimitGib = $state<number>(32);
  let plan = $state<InstallationPlan | null>(null);

  let customMirrorPkg = $state("ark:pkg:kiwix.devdocs.all");
  let customMirrorUrl = $state("");
  let status = $state<string | null>(null);

  function fmt(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.round(b / 1024)} KiB`;
  }

  async function loadCatalogAndPlan() {
    try {
      catalog = await invoke<OverlayPackageManifest[]>("get_seed_catalog");
      await recomputePlan();
    } catch (err) {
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
      status = String(err);
    }
  }

  function togglePkg(id: string) {
    selectedPkgs = selectedPkgs.includes(id)
      ? selectedPkgs.filter((x) => x !== id)
      : [...selectedPkgs, id];
    void recomputePlan();
  }

  function toggleMod(id: OptionalModuleId) {
    selectedMods = selectedMods.includes(id)
      ? selectedMods.filter((x) => x !== id)
      : [...selectedMods, id];
    void recomputePlan();
  }

  async function installPackage(packageId: string) {
    status = `Downloading & verifying ${packageId} (HTTP 206 resumable + SHA-256)…`;
    try {
      await invoke("install_overlay_package", { packageId });
      await onRefreshEngine();
      status = `Activated ${packageId}`;
    } catch (err) {
      status = String(err);
    }
  }

  async function removeInstalled(packageId: string) {
    try {
      await invoke("remove_installed_package", { packageId });
      await onRefreshEngine();
      status = `Unmounted ${packageId}`;
    } catch (err) {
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
      status = "Saved custom mirror to SQLite registry.";
    } catch (err) {
      status = String(err);
    }
  }

  $effect(() => {
    void loadCatalogAndPlan();
  });
</script>

<div class="pkg-page">
  <section class="card">
    <div class="head">
      <div class="title-row">
        <ArkIcon name="res-disk" size={18} {motionTier} />
        <strong>Resource Budget Configurator ("Graphics Settings Bar")</strong>
      </div>
      {#if hardware}
        <span class="ark-mono" style="font-size:11.5px;color:var(--ark-ink-muted)">
          Host Free Disk: {fmt(hardware.free_disk_bytes)} · RAM: {fmt(hardware.available_ram_bytes)} · {hardware.logical_cpu_cores} cores
        </span>
      {/if}
    </div>

    <div class="preset-row">
      {#each [
        { id: "eco", label: "Eco (128M RAM · Static UI)", icon: "mode-eco" },
        { id: "balanced", label: "Balanced (384M RAM)", icon: "mode-balanced" },
        { id: "performance", label: "Performance (1G RAM · Full Tactile)", icon: "mode-performance" },
      ] as p}
        <button
          type="button"
          class={["ark-btn", snapshot?.resource_mode === p.id && "active"]}
          onclick={() => {
            onSetResourceMode(p.id as ResourceMode);
            setTimeout(() => void recomputePlan(), 60);
          }}
        >
          <ArkIcon name={p.icon} size={15} {motionTier} />
          {p.label}
        </button>
      {/each}

      <label class="slider-lbl">
        Budget Ceiling: <b>{customLimitGib} GiB</b>
        <input type="range" min="1" max="256" bind:value={customLimitGib} onchange={applyBudgetSlider} />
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
              <span class="ark-mono">{fmt(row.m.used_bytes)} / {fmt(row.m.limit_bytes)} ({(row.m.utilization_permille / 10).toFixed(1)}%)</span>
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

    <div class="mod-checks">
      {#each MODULES as m}
        <label class="chk-chip">
          <input type="checkbox" checked={selectedMods.includes(m.id)} onchange={() => toggleMod(m.id)} />
          {m.label}
        </label>
      {/each}
    </div>
  </section>

  <section class="card">
    <div class="head">
      <div class="title-row">
        <ArkIcon name="mirror-node" size={18} {motionTier} />
        <strong>Open Knowledge Mirror Catalog (JSON + SQLite WAL)</strong>
      </div>
    </div>

    <div class="cat-grid">
      {#each catalog as item}
        <div class="cat-card">
          <div class="cat-top">
            <label style="display:flex;align-items:center;gap:7px;font-weight:650">
              <input
                type="checkbox"
                checked={selectedPkgs.includes(item.package_id)}
                onchange={() => togglePkg(item.package_id)}
              />
              {item.name}
            </label>
            <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
              {item.license_spdx}
            </span>
          </div>
          <p class="desc">{item.description}</p>
          <div class="cat-foot">
            <span class="ark-mono" style="font-size:11.5px;color:var(--ark-ink-muted)">
              {fmt(item.download_bytes)} (+{fmt(item.estimated_index_bytes)} .arkidx) · {item.mirrors.length} mirror(s)
            </span>
            <button
              type="button"
              class="ark-btn"
              onclick={() => installPackage(item.package_id)}
            >
              <ArkIcon name="act-download" size={14} {motionTier} />
              Download
            </button>
          </div>
        </div>
      {/each}
    </div>

    <div class="mirror-add">
      <select bind:value={customMirrorPkg}>
        {#each catalog as c}
          <option value={c.package_id}>{c.name}</option>
        {/each}
      </select>
      <input bind:value={customMirrorUrl} placeholder="Add custom https:// or file:/// USB mirror URL…" style="flex:1" />
      <button type="button" class="ark-btn" onclick={addMirror}>
        <ArkIcon name="ui-plus" size={14} {motionTier} />
        Add Mirror
      </button>
    </div>
  </section>

  {#if installed.length > 0}
    <section class="card">
      <strong>Installed &amp; Mounted Packages ({installed.length})</strong>
      <div class="inst-list">
        {#each installed as pkg}
          <div class="inst-row">
            <div style="flex:1">
              <strong>{pkg.display_name}</strong>
              <span class="ark-mono" style="font-size:11.5px;color:var(--ark-ink-muted)">
                {" "}· {pkg.id} · {fmt(pkg.archive_bytes)}
              </span>
            </div>
            {#if pkg.id !== "ark:pkg:user.vault"}
              <button type="button" title="Remove Package" onclick={() => removeInstalled(pkg.id)}>
                <ArkIcon name="ui-trash" size={14} {motionTier} />
              </button>
            {/if}
          </div>
        {/each}
      </div>
    </section>
  {/if}

  {#if status}
    <small style="color:var(--ark-ink-muted)">{status}</small>
  {/if}
</div>

<style>
  .pkg-page {
    height: 100%;
    overflow-y: auto;
    padding: 16px 20px;
    display: grid;
    gap: 14px;
    align-content: start;
  }
  .card {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px 16px;
    display: grid;
    gap: 12px;
  }
  .head,
  .title-row,
  .preset-row,
  .mirror-add {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .head {
    justify-content: space-between;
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
    transition: width 0.18s ease;
  }
  .fill.over {
    background: var(--ark-danger);
  }
  .mod-checks {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }
  .chk-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 4px 10px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
  }
  .cat-grid,
  .inst-list {
    display: grid;
    gap: 8px;
  }
  .cat-card,
  .inst-row {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 10px 12px;
  }
  .inst-row {
    display: flex;
    align-items: center;
  }
  .cat-top,
  .cat-foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .desc {
    margin: 5px 0 8px;
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
</style>
