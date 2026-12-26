<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import type {
    HardwareTelemetry,
    InstalledPackageRecord,
    MotionTier,
    OptionalModuleId,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    installed: InstalledPackageRecord[];
    hardware: HardwareTelemetry | null;
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { installed, hardware, motionTier, onRefreshEngine }: Props = $props();

  type TargetDeviceClass =
    | "mobile_android"
    | "mobile_ios"
    | "usb_portable"
    | "desktop"
    | "esp32_micro";

  const DEVICES: {
    id: TargetDeviceClass;
    label: string;
    sub: string;
    icon: string;
    defGib: number;
    ramMib: number;
  }[] = [
    {
      id: "mobile_android",
      label: "Android Phone",
      sub: ".apk + Modules + Data",
      icon: "dev-mobile",
      defGib: 16,
      ramMib: 512,
    },
    {
      id: "mobile_ios",
      label: "iOS / iPadOS",
      sub: "Mobile Knowledge Sync",
      icon: "dev-mobile",
      defGib: 16,
      ramMib: 512,
    },
    {
      id: "usb_portable",
      label: "USB / SD Stick",
      sub: "Self-Seeding Ark Drive",
      icon: "dev-usb",
      defGib: 32,
      ramMib: 512,
    },
    {
      id: "desktop",
      label: "Desktop PC",
      sub: "Win / macOS / Linux",
      icon: "dev-desktop",
      defGib: 64,
      ramMib: 1024,
    },
    {
      id: "esp32_micro",
      label: "ESP32 Micro",
      sub: "#![no_std] .arkmicro",
      icon: "dev-esp32",
      defGib: 1,
      ramMib: 0,
    },
  ];

  const MODULE_OPTIONS: { id: OptionalModuleId; label: string; ramLabel: string }[] = [
    { id: "full_text_search", label: "Full-Text Search (.arkidx)", ramLabel: "48 MiB RAM" },
    { id: "personal_vault", label: "Personal Notes & Clipper", ramLabel: "16 MiB RAM" },
    { id: "learn_flashcards", label: "ARK Learn (FSRS Cards)", ramLabel: "12 MiB RAM" },
    { id: "offline_toolbox", label: "Offline Mini-Apps", ramLabel: "8 MiB RAM" },
    { id: "knowledge_graph", label: "Knowledge Graph", ramLabel: "32 MiB RAM" },
    { id: "offline_maps", label: "Offline Maps (PMTiles)", ramLabel: "24 MiB RAM" },
  ];

  let targetDevice = $state<TargetDeviceClass>("mobile_android");
  let limitGib = $state(16);
  let microMib = $state(32);

  let includeInstaller = $state(true);
  let installerPath = $state("");
  let includeIndexes = $state(true);
  let includeVault = $state(true);
  let includeLearn = $state(true);
  let selectedPkgIds = $state<string[]>([]);
  let didAutoInitPkgs = false;

  let enabledModules = $state<OptionalModuleId[]>([
    "full_text_search",
    "personal_vault",
    "learn_flashcards",
    "offline_toolbox",
  ]);

  let preview = $state<{
    installer_bytes: number;
    archives_bytes: number;
    indexes_bytes: number;
    personal_data_bytes: number;
    total_bundle_bytes: number;
    estimated_target_ram_bytes: number;
    storage_meter: { used_bytes: number; limit_bytes: number; utilization_permille: number; within_budget: boolean };
    ram_meter: { used_bytes: number; limit_bytes: number; utilization_permille: number; within_budget: boolean };
    fits_target: boolean;
    warnings: string[];
  } | null>(null);

  let exportDir = $state("");
  let importDir = $state("");
  let lanSession = $state<{
    pairing_url: string;
    manifest_url: string;
    pairing_token: string;
  } | null>(null);
  let pullUrl = $state("");

  // ESP32 .arkmicro compiler & simulator
  let microOut = $state("");
  let microPreviewKey = $state("Welcome to ARK Ecosystem");
  let microEinkText = $state("");
  let status = $state<string | null>(null);

  const exportablePackages = $derived(
    installed.filter((p) => p.id !== "ark:pkg:user.vault"),
  );

  // Auto-select mounted archives on first load so package sizing isn't 0
  $effect(() => {
    if (!didAutoInitPkgs && exportablePackages.length > 0) {
      didAutoInitPkgs = true;
      selectedPkgIds = exportablePackages.map((p) => p.id);
      void refreshPreview();
    }
  });

  function fmt(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    if (b >= 1024) return `${Math.round(b / 1024)} KiB`;
    return `${b} B`;
  }

  function selectTargetDevice(devId: TargetDeviceClass) {
    targetDevice = devId;
    const meta = DEVICES.find((d) => d.id === devId);
    if (devId === "esp32_micro") {
      includeInstaller = false;
      includeIndexes = false;
      includeLearn = false;
      enabledModules = [];
    } else {
      if (meta) limitGib = meta.defGib;
      if (enabledModules.length === 0) {
        includeInstaller = true;
        includeIndexes = true;
        includeLearn = true;
        enabledModules = [
          "full_text_search",
          "personal_vault",
          "learn_flashcards",
          "offline_toolbox",
        ];
      }
    }
    void refreshPreview();
  }

  function togglePackage(id: string) {
    selectedPkgIds = selectedPkgIds.includes(id)
      ? selectedPkgIds.filter((x) => x !== id)
      : [...selectedPkgIds, id];
    void refreshPreview();
  }

  function toggleModule(id: OptionalModuleId) {
    enabledModules = enabledModules.includes(id)
      ? enabledModules.filter((x) => x !== id)
      : [...enabledModules, id];
    if (id === "full_text_search") {
      includeIndexes = enabledModules.includes("full_text_search");
    }
    void refreshPreview();
  }

  function buildSelectionPayload() {
    const isMicro = targetDevice === "esp32_micro";
    const storageLimitBytes = isMicro
      ? Math.round(microMib * 1024 ** 2)
      : Math.round(limitGib * 1024 ** 3);
    const ramLimitBytes = isMicro
      ? 64 * 1024
      : targetDevice === "desktop"
        ? 1024 * 1024 ** 2
        : 512 * 1024 ** 2;

    const pkgs = exportablePackages
      .filter((p) => selectedPkgIds.includes(p.id))
      .map((p) => ({
        package_id: p.id,
        name: p.display_name,
        version: p.version,
        format: p.format,
        license_spdx: p.license_spdx,
        archive_bytes: p.archive_bytes,
        index_bytes: p.index_bytes,
        archive_source_path: null,
        index_source_dir: null,
      }));

    return {
      profile_id: `ark:profile:porter.${targetDevice}`,
      profile_name: `ARK ${targetDevice} Bundle`,
      target_device: targetDevice,
      target_storage_limit_bytes: storageLimitBytes,
      target_ram_limit_bytes: ramLimitBytes,
      app_installer:
        !isMicro && includeInstaller
          ? {
              target_class: targetDevice,
              file_name:
                targetDevice === "mobile_android"
                  ? "ark-android-arm64.apk"
                  : "ark-portable-installer.bin",
              version: "0.1.0",
              size_bytes: 9 * 1024 ** 2,
              source_path: installerPath.trim() || null,
            }
          : null,
      enabled_modules: isMicro ? [] : enabledModules,
      packages: pkgs,
      include_prebuilt_indexes: !isMicro && includeIndexes,
      include_personal_vault: includeVault,
      estimated_vault_bytes: isMicro ? 256 * 1024 : 2 * 1024 ** 2,
      include_learn_progress: !isMicro && includeLearn,
      estimated_learn_bytes: 512 * 1024,
    };
  }

  async function refreshPreview() {
    try {
      preview = await invoke("preview_porter_budget", {
        selection: buildSelectionPayload(),
      });
    } catch (err) {
      status = String(err);
    }
  }

  async function exportBundle() {
    if (!exportDir.trim()) {
      status = "Enter a destination folder or USB drive path first.";
      return;
    }
    try {
      const sel = buildSelectionPayload();
      if (sel.app_installer && !sel.app_installer.source_path) {
        sel.app_installer = null;
      }
      const man = await invoke<{ total_bundle_bytes: number }>("export_porter_bundle", {
        selection: sel,
        destDir: exportDir.trim(),
        enforceBudget: true,
      });
      status = `Exported verified bundle (${fmt(man.total_bundle_bytes)} + README-INSTALL.html) to ${exportDir}`;
    } catch (err) {
      status = String(err);
    }
  }

  async function startWifiTransfer() {
    if (!exportDir.trim()) {
      status = "Choose a staging/export folder path first to serve over Wi-Fi.";
      return;
    }
    try {
      await exportBundle();
      lanSession = await invoke("start_porter_lan_server", {
        bundleDir: exportDir.trim(),
        bindAddr: "0.0.0.0:0",
      });
      await onRefreshEngine();
      status = "Local Wi-Fi transfer server live (one-time token active).";
    } catch (err) {
      status = String(err);
    }
  }

  async function stopWifiTransfer() {
    await invoke("stop_porter_lan_server");
    lanSession = null;
    await onRefreshEngine();
  }

  async function importFromDir() {
    if (!importDir.trim()) return;
    try {
      const rep = await invoke<{ copied_files: number; skipped_identical_files: number }>(
        "import_porter_bundle",
        { bundleDir: importDir.trim() },
      );
      await onRefreshEngine();
      status = `Imported ${rep.copied_files} files (${rep.skipped_identical_files} skipped by SHA-256 dedup).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function pullOverLan() {
    if (!pullUrl.trim()) return;
    try {
      const rep = await invoke<{ copied_files: number; skipped_identical_files: number }>(
        "pull_porter_lan_bundle",
        { pairingUrl: pullUrl.trim() },
      );
      await onRefreshEngine();
      status = `Pulled ${rep.copied_files} files over Wi-Fi (${rep.skipped_identical_files} deduplicated).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function compileMicro() {
    if (!microOut.trim()) {
      status = "Specify an output .arkmicro file path (e.g. ./ark-micro.arkmicro).";
      return;
    }
    try {
      const rep = await invoke<{
        entry_count: number;
        final_file_bytes: number;
        crc32_hex: string;
      }>("compile_esp32_arkmicro", {
        packageIds: selectedPkgIds,
        includeVault,
        sdBudgetBytes: Math.round(microMib * 1024 ** 2),
        outputPath: microOut.trim(),
      });
      status = `Compiled ESP32 .arkmicro: ${rep.entry_count} articles (${fmt(rep.final_file_bytes)}, CRC32 ${rep.crc32_hex})`;
      const eink = await invoke<{ title: string; page_text: string; total_pages: number }>(
        "preview_esp32_eink_page",
        {
          arkmicroPath: microOut.trim(),
          key: microPreviewKey,
          cols: 36,
          rows: 8,
          pageIndex: 0,
        },
      );
      microEinkText = `[${eink.title} — Page 1/${eink.total_pages}]\n${eink.page_text}`;
    } catch (err) {
      status = String(err);
    }
  }

  $effect(() => {
    void refreshPreview();
  });

  function pctOfLimit(bytes: number, limit: number): number {
    if (limit <= 0) return 0;
    return Math.min(100, (bytes / limit) * 100);
  }
</script>

<div class="porter-page">
  <section class="panel">
    <div class="panel-top">
      <div>
        <strong>1. Target Device &amp; Capacity Budget</strong>
        <div class="sub-hint">
          Pick the device you are transferring to and fit your chosen knowledge packages inside its storage bar.
        </div>
      </div>
      {#if hardware}
        <span class="ark-mono host-chip">
          This PC Free Disk: {fmt(hardware.free_disk_bytes)}
        </span>
      {/if}
    </div>

    <div class="dev-grid">
      {#each DEVICES as d}
        <button
          type="button"
          class={["dev-card", targetDevice === d.id && "active"]}
          onclick={() => selectTargetDevice(d.id)}
        >
          <ArkIcon name={d.icon} size={22} {motionTier} />
          <div>
            <strong>{d.label}</strong>
            <span>{d.sub}</span>
          </div>
        </button>
      {/each}
    </div>

    <div class="budget-stage">
      {#if targetDevice === "esp32_micro"}
        <div class="slider-header">
          <span>ESP32 SD / Flash Budget: <b>{microMib} MiB</b></span>
          <div class="quick-caps">
            {#each [8, 16, 32, 64, 128, 256] as cap}
              <button
                type="button"
                class={["cap-pill ark-mono", microMib === cap && "active"]}
                onclick={() => {
                  microMib = cap;
                  void refreshPreview();
                }}
              >
                {cap}M
              </button>
            {/each}
          </div>
        </div>
        <input
          type="range"
          min="4"
          max="512"
          step="4"
          bind:value={microMib}
          oninput={refreshPreview}
        />
      {:else}
        <div class="slider-header">
          <span>Target Storage Limit: <b>{limitGib} GiB</b></span>
          <div class="quick-caps">
            {#each [4, 8, 16, 32, 64, 128] as cap}
              <button
                type="button"
                class={["cap-pill ark-mono", limitGib === cap && "active"]}
                onclick={() => {
                  limitGib = cap;
                  void refreshPreview();
                }}
              >
                {cap} GB
              </button>
            {/each}
          </div>
        </div>
        <input
          type="range"
          min="2"
          max="128"
          step="1"
          bind:value={limitGib}
          oninput={refreshPreview}
        />
      {/if}

      {#if preview}
        <div class="segmented-meter">
          <div class="meter-head">
            <span>
              Total Selected: <b>{fmt(preview.total_bundle_bytes)}</b> of{" "}
              <b>{fmt(preview.storage_meter.limit_bytes)}</b>
            </span>
            <span
              class="fit-badge ark-mono"
              style="color: {preview.fits_target ? 'var(--ark-ok)' : 'var(--ark-danger)'}"
            >
              {(preview.storage_meter.utilization_permille / 10).toFixed(1)}% ·{" "}
              {preview.fits_target ? "FITS TARGET ✓" : "OVER BUDGET !"}
            </span>
          </div>

          <div class="seg-track">
            <div
              class="seg seg-app"
              style="width: {pctOfLimit(preview.installer_bytes, preview.storage_meter.limit_bytes)}%"
              title="App Installer: {fmt(preview.installer_bytes)}"
            ></div>
            <div
              class="seg seg-arch"
              style="width: {pctOfLimit(preview.archives_bytes, preview.storage_meter.limit_bytes)}%"
              title="Knowledge Archives: {fmt(preview.archives_bytes)}"
            ></div>
            <div
              class="seg seg-idx"
              style="width: {pctOfLimit(preview.indexes_bytes, preview.storage_meter.limit_bytes)}%"
              title="Search Indexes: {fmt(preview.indexes_bytes)}"
            ></div>
            <div
              class="seg seg-vault"
              style="width: {pctOfLimit(preview.personal_data_bytes, preview.storage_meter.limit_bytes)}%"
              title="Vault & Flashcards: {fmt(preview.personal_data_bytes)}"
            ></div>
          </div>

          <div class="seg-legend">
            <span><i class="dot seg-app"></i> App: {fmt(preview.installer_bytes)}</span>
            <span><i class="dot seg-arch"></i> Archives: {fmt(preview.archives_bytes)}</span>
            <span><i class="dot seg-idx"></i> Indexes: {fmt(preview.indexes_bytes)}</span>
            <span><i class="dot seg-vault"></i> Vault/Learn: {fmt(preview.personal_data_bytes)}</span>
            <span class="ram-readout ark-mono">
              Est. Target RAM: {fmt(preview.estimated_target_ram_bytes)} / {fmt(preview.ram_meter.limit_bytes)}
            </span>
          </div>

          {#if preview.warnings.length > 0}
            <div class="warn-list">
              {#each preview.warnings as w}
                <div>⚠ {w}</div>
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </section>

  <section class="panel">
    <div class="two-col-picker">
      <div class="picker-col">
        <div class="col-header">
          <strong>2. Knowledge Packages ({selectedPkgIds.length}/{exportablePackages.length})</strong>
          {#if exportablePackages.length > 0}
            <button
              type="button"
              class="ark-btn"
              style="font-size:11px;padding:2px 8px"
              onclick={() => {
                selectedPkgIds =
                  selectedPkgIds.length === exportablePackages.length
                    ? []
                    : exportablePackages.map((p) => p.id);
                void refreshPreview();
              }}
            >
              {selectedPkgIds.length === exportablePackages.length ? "Clear All" : "Select All"}
            </button>
          {/if}
        </div>

        {#if exportablePackages.length === 0}
          <div class="empty-pkgs">
            No external archives downloaded yet. Personal Vault notes can still be transferred, or download Kiwix packages in <b>Packages &amp; Mirrors</b>.
          </div>
        {:else}
          <div class="check-list">
            {#each exportablePackages as pkg}
              <label class="item-chk">
                <input
                  type="checkbox"
                  checked={selectedPkgIds.includes(pkg.id)}
                  onchange={() => togglePackage(pkg.id)}
                />
                <span class="item-name">{pkg.display_name}</span>
                <span class="ark-mono item-size">{fmt(pkg.archive_bytes)}</span>
              </label>
            {/each}
          </div>
        {/if}

        <label class="item-chk" style="margin-top:4px">
          <input type="checkbox" bind:checked={includeVault} onchange={refreshPreview} />
          <span class="item-name">Personal Markdown Vault &amp; Web Clips</span>
          <span class="ark-mono item-size">{targetDevice === "esp32_micro" ? "~256 KiB" : "~2.0 MiB"}</span>
        </label>
      </div>

      {#if targetDevice !== "esp32_micro"}
        <div class="picker-col">
          <div class="col-header">
            <strong>3. Included App &amp; Engine Modules</strong>
          </div>

          <div class="check-list">
            <label class="item-chk">
              <input type="checkbox" bind:checked={includeInstaller} onchange={refreshPreview} />
              <span class="item-name">Bundle ARK Program Installer (.apk / binary)</span>
              <span class="ark-mono item-size">~9.0 MiB</span>
            </label>

            {#each MODULE_OPTIONS as mod}
              <label class="item-chk">
                <input
                  type="checkbox"
                  checked={enabledModules.includes(mod.id)}
                  onchange={() => toggleModule(mod.id)}
                />
                <span class="item-name">{mod.label}</span>
                <span class="ark-mono item-size">{mod.ramLabel}</span>
              </label>
            {/each}
          </div>

          {#if includeInstaller}
            <input
              bind:value={installerPath}
              placeholder="Optional path to local ARK installer (.apk / .exe)…"
              style="font-size:12px"
            />
          {/if}
        </div>
      {/if}
    </div>
  </section>

  {#if targetDevice === "esp32_micro"}
    <section class="panel">
      <div style="display:flex;align-items:center;gap:8px">
        <ArkIcon name="dev-esp32" size={18} {motionTier} />
        <strong>3. ESP32 #![no_std] .arkmicro Compiler &amp; E-Ink Simulator</strong>
      </div>
      <div class="row">
        <input
          bind:value={microOut}
          placeholder="Output .arkmicro file path (e.g. D:/ark.arkmicro)"
          style="flex:1"
        />
        <input
          bind:value={microPreviewKey}
          placeholder="Article title to preview on E-Ink…"
          style="width:230px"
        />
        <button type="button" class="ark-btn-primary" onclick={compileMicro}>
          Compile .arkmicro
        </button>
      </div>
      {#if microEinkText}
        <pre class="eink-screen ark-mono">{microEinkText}</pre>
      {/if}
    </section>
  {:else}
    <section class="panel">
      <strong>4. Transfer via USB / SD Folder or Local Wi-Fi Pairing</strong>
      <div class="row">
        <input
          bind:value={exportDir}
          placeholder="Destination USB drive or folder path…"
          style="flex:1"
        />
        <button type="button" class="ark-btn" onclick={exportBundle}>
          <ArkIcon name="act-export" size={15} {motionTier} />
          Export to USB
        </button>
        <button type="button" class="ark-btn-primary" onclick={startWifiTransfer}>
          <ArkIcon name="act-qr" size={15} {motionTier} />
          Serve over Wi-Fi
        </button>
      </div>

      {#if lanSession}
        <div class="lan-box">
          <div>
            <strong>Wi-Fi Pairing Portal Live (Zero Internet Required)</strong>
            <div class="ark-mono" style="font-size:12.5px;margin-top:3px">
              {lanSession.pairing_url}
            </div>
          </div>
          <div style="display:flex;gap:6px">
            <button
              type="button"
              class="ark-btn"
              onclick={() => navigator.clipboard.writeText(lanSession!.pairing_url)}
            >
              <ArkIcon name="ui-copy" size={14} {motionTier} />
              Copy Link
            </button>
            <button type="button" class="ark-btn" onclick={stopWifiTransfer}>Stop</button>
          </div>
        </div>
      {/if}

      <div class="row" style="border-top:1px solid var(--ark-line);padding-top:10px">
        <input bind:value={importDir} placeholder="Import from USB folder…" style="flex:1" />
        <button type="button" class="ark-btn" onclick={importFromDir}>Import USB</button>
        <input
          bind:value={pullUrl}
          placeholder="http://192.168.x.x:port/pair/token"
          style="flex:1"
        />
        <button type="button" class="ark-btn" onclick={pullOverLan}>Pull Wi-Fi</button>
      </div>
    </section>
  {/if}

  {#if status}
    <div class="status-bar">{status}</div>
  {/if}
</div>

<style>
  .porter-page {
    height: 100%;
    overflow-y: auto;
    padding: 16px 20px;
    display: grid;
    gap: 14px;
    align-content: start;
  }
  .panel {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px 16px;
    display: grid;
    gap: 12px;
  }
  .panel-top {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 10px;
    flex-wrap: wrap;
  }
  .sub-hint {
    font-size: 12px;
    color: var(--ark-ink-muted);
    margin-top: 2px;
  }
  .host-chip {
    font-size: 11.5px;
    padding: 4px 9px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
  }
  .dev-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    gap: 8px;
  }
  .dev-card {
    text-align: left;
    padding: 10px 12px;
    background: var(--ark-bg-card);
    border: 1.5px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    align-items: center;
    gap: 10px;
  }
  .dev-card.active {
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 11%, var(--ark-bg-card));
  }
  .dev-card div {
    display: grid;
  }
  .dev-card span {
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .budget-stage {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 12px 14px;
    display: grid;
    gap: 9px;
  }
  .slider-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    font-size: 13px;
  }
  .quick-caps {
    display: flex;
    gap: 4px;
    flex-wrap: wrap;
  }
  .cap-pill {
    padding: 2px 8px;
    font-size: 11px;
    border: 1px solid var(--ark-line);
    border-radius: 5px;
    background: var(--ark-bg-elev);
  }
  .cap-pill.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
  }
  .segmented-meter {
    display: grid;
    gap: 7px;
    margin-top: 2px;
  }
  .meter-head,
  .lan-box {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    font-size: 12.5px;
  }
  .fit-badge {
    font-weight: 700;
  }
  .seg-track {
    height: 13px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: 99px;
    overflow: hidden;
    display: flex;
  }
  .seg {
    height: 100%;
    transition: width 0.18s ease;
  }
  .seg-app {
    background: var(--ark-accent);
  }
  .seg-arch {
    background: var(--ark-ok);
  }
  .seg-idx {
    background: var(--ark-warn);
  }
  .seg-vault {
    background: var(--ark-ink-muted);
  }
  .seg-legend {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .seg-legend span {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    display: inline-block;
  }
  .ram-readout {
    margin-left: auto;
  }
  .warn-list {
    font-size: 11.5px;
    color: var(--ark-warn);
    display: grid;
    gap: 2px;
  }
  .two-col-picker {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(270px, 1fr));
    gap: 14px;
  }
  .picker-col {
    display: grid;
    gap: 8px;
    align-content: start;
  }
  .col-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 13px;
  }
  .check-list {
    display: grid;
    gap: 5px;
  }
  .item-chk {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 7px 10px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
    cursor: pointer;
  }
  .item-name {
    flex: 1;
    font-weight: 550;
  }
  .item-size {
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .empty-pkgs {
    padding: 12px;
    background: var(--ark-bg-card);
    border: 1px dashed var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
    color: var(--ark-ink-muted);
    line-height: 1.5;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .lan-box {
    padding: 10px 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
  }
  .eink-screen {
    margin: 0;
    padding: 14px;
    background: #EFEBD8;
    color: #1E1C1A;
    border: 2px solid #2A2428;
    border-radius: 6px;
    font-size: 12.5px;
    max-width: 390px;
  }
  .status-bar {
    padding: 8px 12px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
  }
</style>
