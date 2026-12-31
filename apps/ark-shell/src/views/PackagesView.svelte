<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen, type UnlistenFn } from "@tauri-apps/api/event";
  import { pickOpenFile } from "../lib/dialogs";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    DownloadProgressEvent,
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
  import ArkLottie from "../components/ArkLottie.svelte";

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

  type StoreTab =
    | "all"
    | "starters"
    | "encyclopedia"
    | "books"
    | "medicine"
    | "tech"
    | "maps";
  let activeTab = $state<StoreTab>("all");
  let langFilter = $state<"all" | "ru" | "en">("all");
  let catalogQuery = $state("");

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
  let progressByPkg = $state<Record<string, DownloadProgressEvent>>({});

  let customMirrorPkg = $state("ark:pkg:kiwix.alpinelinux.en");
  let customMirrorUrl = $state("");
  let refreshingMirrors = $state(false);
  let status = $state<string | null>(null);
  let isError = $state(false);
  let justVerified = $state(false);

  const installedIdSet = $derived(new Set(installed.map((p) => p.id)));

  const filteredCatalog = $derived.by(() => {
    const q = catalogQuery.trim().toLowerCase();
    return catalog.filter((c) => {
      if (activeTab === "starters" && c.download_bytes > 50 * 1024 ** 2) return false;
      if (activeTab === "maps" && c.format !== "pmtiles" && c.category !== "maps") return false;
      if (activeTab === "encyclopedia" && c.category !== "encyclopedia") return false;
      if (activeTab === "books" && c.category !== "books") return false;
      if (activeTab === "medicine" && c.category !== "medicine" && c.category !== "survival")
        return false;
      if (activeTab === "tech" && c.category !== "computing" && c.category !== "engineering")
        return false;
      if (langFilter !== "all" && !c.languages.includes(langFilter)) return false;
      if (
        q &&
        !c.name.toLowerCase().includes(q) &&
        !c.description.toLowerCase().includes(q) &&
        !c.package_id.toLowerCase().includes(q) &&
        !c.category.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    });
  });

  function fmt(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.round(b / 1024)} KiB`;
  }

  function fmtSpeed(bps: number): string {
    if (bps <= 0) return "connecting…";
    if (bps >= 1024 ** 2) return `${(bps / 1024 ** 2).toFixed(1)} MB/s`;
    return `${Math.round(bps / 1024)} KB/s`;
  }

  function fmtEta(secs: number | null): string {
    if (secs === null || secs < 0) return "";
    if (secs < 60) return `${secs}s left`;
    const mins = Math.floor(secs / 60);
    if (mins < 60) return `${mins}m ${secs % 60}s left`;
    const hrs = Math.floor(mins / 60);
    return `${hrs}h ${mins % 60}m left`;
  }

  function stageLabel(stage: DownloadProgressEvent["stage"]): string {
    switch (stage) {
      case "downloading":
        return "Downloading";
      case "verifying":
        return "Verifying SHA-256";
      case "activating":
        return "Saving to disk";
      case "indexing":
        return "Indexing search & graph";
      case "cancelled":
        return "Paused";
      case "done":
        return "Ready";
    }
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
    justVerified = false;
    progressByPkg = {
      ...progressByPkg,
      [manifest.package_id]: {
        package_id: manifest.package_id,
        stage: "downloading",
        received_bytes: 0,
        total_bytes: manifest.download_bytes,
        percent: 0,
        speed_bytes_per_sec: 0,
        eta_seconds: null,
        mirror_url: null,
      },
    };
    status = `Downloading "${manifest.name}" (${fmt(manifest.download_bytes)})…`;
    try {
      await invoke("install_overlay_package", {
        packageId: manifest.package_id,
        manifest,
      });
      await onRefreshEngine();
      const next = { ...progressByPkg };
      delete next[manifest.package_id];
      progressByPkg = next;
      status =
        manifest.format === "pmtiles"
          ? `Downloaded & mounted map "${manifest.name}". Open Offline Maps to explore!`
          : `Installed, verified, and indexed "${manifest.name}". Ready in Library!`;
      justVerified = true;
    } catch (err) {
      const msg = String(err);
      const lower = msg.toLowerCase();
      if (lower.includes("cancelled and partial file removed")) {
        isError = false;
        const next = { ...progressByPkg };
        delete next[manifest.package_id];
        progressByPkg = next;
        status = `Cancelled "${manifest.name}" and removed partial file.`;
      } else if (lower.includes("paused by user")) {
        isError = false;
        status = `Paused "${manifest.name}". Partial file kept — click Resume Download or Cancel.`;
      } else {
        isError = true;
        status = `Download failed: ${msg}`;
        const next = { ...progressByPkg };
        delete next[manifest.package_id];
        progressByPkg = next;
      }
    } finally {
      installingId = null;
    }
  }

  async function pauseDownload(packageId: string) {
    try {
      await invoke("cancel_overlay_download", { packageId, discardPartial: false });
    } catch {}
  }

  async function cancelAndDiscardDownload(packageId: string, name?: string) {
    try {
      await invoke("cancel_overlay_download", { packageId, discardPartial: true });
      if (installingId !== packageId) {
        const next = { ...progressByPkg };
        delete next[packageId];
        progressByPkg = next;
        isError = false;
        status = `Cancelled "${name ?? packageId}" and removed partial file.`;
      }
    } catch (err) {
      isError = true;
      status = String(err);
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

  async function refreshRemoteCatalog() {
    refreshingMirrors = true;
    isError = false;
    status = "Checking GitHub for updated mirror catalog feed…";
    try {
      const count = await invoke<number>("refresh_remote_mirror_catalog", { url: null });
      await loadCatalogAndPlan();
      await onRefreshEngine();
      status = `Mirror catalog updated (${count} verified packages available).`;
    } catch (err) {
      const msg = String(err);
      if (msg.toLowerCase().includes("rollback") || msg.toLowerCase().includes("generation")) {
        isError = false;
        status = "Your mirror catalog is already on the latest generation ✓";
      } else {
        isError = true;
        status = `Mirror update failed: ${msg}`;
      }
    } finally {
      refreshingMirrors = false;
    }
  }

  async function importOfflineCatalogFile() {
    const picked = await pickOpenFile(
      "Import Offline Mirror Catalog Feed (.json)",
      "Catalog JSON",
      ["json"],
    );
    if (!picked) return;
    try {
      const count = await invoke<number>("import_mirror_catalog_from_file", {
        filePath: picked,
      });
      await loadCatalogAndPlan();
      await onRefreshEngine();
      isError = false;
      status = `Imported offline mirror feed (${count} packages).`;
    } catch (err) {
      isError = true;
      status = String(err);
    }
  }

  $effect(() => {
    void loadCatalogAndPlan();
    let unlisten: UnlistenFn | null = null;
    void listen<DownloadProgressEvent>("ark://download-progress", (event) => {
      const evt = event.payload;
      progressByPkg = {
        ...progressByPkg,
        [evt.package_id]: evt,
      };
    }).then((fn) => {
      unlisten = fn;
    });
    return () => {
      if (unlisten) unlisten();
    };
  });
</script>

<div class="store-page">
  <header class="store-hero">
    <div>
      <h2>Knowledge Catalog &amp; Downloads</h2>
      <p>Pick ready-made offline encyclopaedias, developer manuals, and vector maps. Every download is resumable (HTTP 206), SHA-256 verified, and stored inside your workspace folder.</p>
    </div>
    <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap">
      <button
        type="button"
        class="ark-btn"
        disabled={refreshingMirrors}
        title="Fetch latest mirror catalog feed from GitHub without reinstalling ARK"
        onclick={refreshRemoteCatalog}
      >
        <ArkIcon name="ui-refresh" size={14} {motionTier} />
        {refreshingMirrors ? "Updating…" : "Update Mirrors"}
      </button>
      <button
        type="button"
        class="ark-btn"
        title="Import a mirror catalog .json file offline from USB"
        onclick={importOfflineCatalogFile}
      >
        <ArkIcon name="act-import" size={14} {motionTier} />
        Import Feed…
      </button>
      {#if hardware}
        <div class="disk-pill ark-mono">
          <ArkIcon name="res-disk" size={14} {motionTier} />
          Free Disk: <b>{fmt(hardware.free_disk_bytes)}</b>
        </div>
      {/if}
    </div>
  </header>

  {#if installingId && progressByPkg[installingId]}
    {#each [progressByPkg[installingId]] as activeEvt}
      <div class="live-banner">
        <div class="live-banner-top">
          <div style="display:flex;align-items:center;gap:9px">
            <ArkLottie name="special-indexing-pulse" size={28} loop={true} {motionTier} />
            <strong>
              {stageLabel(activeEvt.stage)} · {catalog.find((c) => c.package_id === activeEvt.package_id)?.name ?? activeEvt.package_id}
            </strong>
          </div>
          <div class="live-stats ark-mono">
            <span>{activeEvt.percent.toFixed(1)}%</span>
            <span>·</span>
            <span>{fmt(activeEvt.received_bytes)} / {fmt(activeEvt.total_bytes)}</span>
            {#if activeEvt.stage === "downloading"}
              <span>·</span>
              <span>{fmtSpeed(activeEvt.speed_bytes_per_sec)}</span>
              {#if activeEvt.eta_seconds !== null}
                <span>·</span>
                <span>{fmtEta(activeEvt.eta_seconds)}</span>
              {/if}
            {/if}
            {#if activeEvt.stage === "downloading"}
              <button
                type="button"
                class="ark-btn pause-btn"
                title="Pause and keep partial file to resume later"
                onclick={() => pauseDownload(activeEvt.package_id)}
              >
                <ArkIcon name="act-pause" size={12} {motionTier} />
                Pause
              </button>
              <button
                type="button"
                class="ark-btn pause-btn"
                style="color:var(--ark-danger);border-color:color-mix(in srgb, var(--ark-danger) 45%, var(--ark-line))"
                title="Cancel download and delete partial file"
                onclick={() =>
                  cancelAndDiscardDownload(
                    activeEvt.package_id,
                    catalog.find((c) => c.package_id === activeEvt.package_id)?.name,
                  )}
              >
                <ArkIcon name="ui-close" size={12} motionTier="off" />
                Cancel
              </button>
            {/if}
          </div>
        </div>
        <div class="dl-track">
          <div
            class={[
              "dl-fill",
              (activeEvt.stage === "verifying" || activeEvt.stage === "indexing") && "dl-pulse",
            ]}
            style="width: {Math.max(2, Math.min(100, activeEvt.percent))}%"
          ></div>
        </div>
      </div>
    {/each}
  {:else if status}
    <div class={["status-banner", isError && "err"]} style="display:flex;align-items:center;gap:10px">
      {#if justVerified && !isError}
        <ArkLottie name="special-verify-success" size={32} loop={false} {motionTier} />
      {/if}
      <span>{status}</span>
    </div>
  {/if}

  <div style="display:flex;gap:10px;align-items:center;flex-wrap:wrap;justify-content:space-between">
    <nav class="cat-tabs" aria-label="Catalog Categories">
      {#each [
        { id: "all", label: `All (${catalog.length})` },
        { id: "starters", label: "Quick Starters (<50 MB)" },
        { id: "encyclopedia", label: "Encyclopaedias" },
        { id: "books", label: "Books & Dictionaries" },
        { id: "medicine", label: "Medicine & Survival" },
        { id: "tech", label: "Tech & Engineering" },
        { id: "maps", label: "Offline Maps" },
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

    <div style="display:flex;gap:6px;align-items:center;flex-wrap:wrap">
      <div style="display:inline-flex;gap:2px;padding:2px;background:var(--ark-bg-elev);border:1px solid var(--ark-line);border-radius:var(--ark-radius-sm)">
        {#each [
          { id: "all", label: "All Lang" },
          { id: "ru", label: "RU" },
          { id: "en", label: "EN" },
        ] as lf}
          <button
            type="button"
            class={["cat-tab", langFilter === lf.id && "active"]}
            style="padding:3px 9px;font-size:11.5px"
            onclick={() => (langFilter = lf.id as typeof langFilter)}
          >
            {lf.label}
          </button>
        {/each}
      </div>
      <input
        bind:value={catalogQuery}
        placeholder="Filter catalog (Python, Wiki, Med…)"
        style="width:210px;font-size:12px"
      />
    </div>
  </div>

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

        {#if progressByPkg[item.package_id] && progressByPkg[item.package_id].stage !== "done"}
          {#each [progressByPkg[item.package_id]] as evt}
            <div class="card-progress">
              <div class="cp-top ark-mono">
                <span>{stageLabel(evt.stage)}</span>
                <span>
                  {evt.percent.toFixed(1)}%
                  {#if evt.stage === "downloading" && evt.speed_bytes_per_sec > 0}
                    · {fmtSpeed(evt.speed_bytes_per_sec)}
                  {/if}
                </span>
              </div>
              <div class="dl-track thin">
                <div
                  class={[
                    "dl-fill",
                    evt.stage === "cancelled" && "dl-paused",
                    (evt.stage === "verifying" || evt.stage === "indexing") && "dl-pulse",
                  ]}
                  style="width: {Math.max(2, Math.min(100, evt.percent))}%"
                ></div>
              </div>
              {#if evt.stage === "downloading"}
                <div class="cp-foot">
                  <span class="ark-mono">
                    {fmt(evt.received_bytes)} / {fmt(evt.total_bytes)}
                    {#if evt.eta_seconds !== null} · {fmtEta(evt.eta_seconds)}{/if}
                  </span>
                  <div style="display:flex;gap:5px">
                    <button
                      type="button"
                      class="ark-btn pause-btn"
                      title="Pause and keep partial file"
                      onclick={() => pauseDownload(item.package_id)}
                    >
                      Pause
                    </button>
                    <button
                      type="button"
                      class="ark-btn pause-btn"
                      style="color:var(--ark-danger)"
                      title="Cancel download and delete partial file"
                      onclick={() => cancelAndDiscardDownload(item.package_id, item.name)}
                    >
                      Cancel
                    </button>
                  </div>
                </div>
              {:else if evt.stage === "cancelled"}
                <div style="display:flex;gap:6px;margin-top:4px">
                  <button
                    type="button"
                    class="ark-btn-primary"
                    style="justify-content:center;flex:1"
                    disabled={installingId !== null}
                    onclick={() => installPackage(item)}
                  >
                    <ArkIcon name="act-play" size={13} {motionTier} />
                    Resume ({fmt(evt.received_bytes)})
                  </button>
                  <button
                    type="button"
                    class="ark-btn"
                    style="color:var(--ark-danger)"
                    title="Discard partial download file"
                    onclick={() => cancelAndDiscardDownload(item.package_id, item.name)}
                  >
                    Cancel
                  </button>
                </div>
              {/if}
            </div>
          {/each}
        {:else}
          <div class="pkg-actions">
            {#if installedIdSet.has(item.package_id)}
              <button
                type="button"
                class="ark-btn installed-btn"
                style="flex:1;justify-content:center"
                onclick={() =>
                  workspaceStore.openView(item.format === "pmtiles" ? "atlas" : "library")}
              >
                Installed ✓ · {item.format === "pmtiles" ? "Open Maps" : "Open Library"}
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
                Download ({fmt(item.download_bytes)})
              </button>
            {/if}
          </div>
        {/if}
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
  .live-banner {
    padding: 12px 14px;
    border-radius: var(--ark-radius);
    background: var(--ark-bg-elev);
    border: 1.5px solid var(--ark-accent);
    display: grid;
    gap: 9px;
  }
  .live-banner-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    font-size: 13px;
  }
  .live-stats {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    flex-wrap: wrap;
  }
  .pause-btn {
    padding: 3px 9px;
    font-size: 11px;
  }
  .dl-track {
    height: 10px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: 99px;
    overflow: hidden;
  }
  .dl-track.thin {
    height: 7px;
  }
  .dl-fill {
    height: 100%;
    background: linear-gradient(90deg, var(--ark-accent), var(--ark-ok));
    border-radius: 99px;
    transition: width 0.18s ease;
  }
  .dl-fill.dl-paused {
    background: var(--ark-warn);
  }
  .dl-fill.dl-pulse {
    animation: ark-bar-pulse 1.2s ease-in-out infinite;
  }
  @keyframes ark-bar-pulse {
    0%, 100% { opacity: 1; }
    50% { opacity: 0.55; }
  }
  .card-progress {
    display: grid;
    gap: 5px;
    padding: 8px 10px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
  }
  .cp-top,
  .cp-foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 10.8px;
    color: var(--ark-ink-muted);
    gap: 8px;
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
