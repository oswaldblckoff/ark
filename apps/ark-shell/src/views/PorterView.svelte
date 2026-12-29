<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { pickDirectory, pickSaveFile } from "../lib/dialogs";
  import type {
    HardwareTelemetry,
    InstalledPackageRecord,
    MotionTier,
    OptionalModuleId,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";
  import ArkLottie from "../components/ArkLottie.svelte";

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
  }[] = [
    { id: "usb_portable", label: "USB / SD Drive", sub: "Self-contained copy", icon: "dev-usb", defGib: 32 },
    { id: "mobile_android", label: "Android Phone", sub: "Wi-Fi or cable copy", icon: "dev-mobile", defGib: 16 },
    { id: "desktop", label: "Another PC", sub: "Windows / macOS / Linux", icon: "dev-desktop", defGib: 64 },
    { id: "esp32_micro", label: "ESP32 Micro", sub: "Tiny .arkmicro file", icon: "dev-esp32", defGib: 1 },
  ];

  let flowMode = $state<"send" | "receive">("send");
  let wizardStep = $state<1 | 2 | 3>(1);

  let targetDevice = $state<TargetDeviceClass>("usb_portable");
  let limitGib = $state(32);
  let microMib = $state(32);
  let includeIndexes = $state(true);
  let includeVault = $state(true);
  let includeLearn = $state(true);
  let selectedPkgIds = $state<string[]>([]);
  let enabledModules = $state<OptionalModuleId[]>([
    "full_text_search",
    "personal_vault",
    "learn_flashcards",
  ]);
  let didInit = false;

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
  let pullUrl = $state("");
  let lanSession = $state<{ pairing_url: string } | null>(null);
  let microOut = $state("");
  let microEinkText = $state("");
  let status = $state<string | null>(null);

  const exportablePackages = $derived(installed.filter((p) => p.id !== "ark:pkg:user.vault"));

  $effect(() => {
    if (!didInit && exportablePackages.length > 0) {
      didInit = true;
      selectedPkgIds = exportablePackages.map((p) => p.id);
      void refreshPreview();
    }
  });

  function fmt(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.max(1, Math.round(b / 1024))} KiB`;
  }

  function buildSelectionPayload() {
    const isMicro = targetDevice === "esp32_micro";
    return {
      profile_id: `ark:profile:porter.${targetDevice}`,
      profile_name: `ARK ${targetDevice} Bundle`,
      target_device: targetDevice,
      target_storage_limit_bytes: isMicro
        ? Math.round(microMib * 1024 ** 2)
        : Math.round(limitGib * 1024 ** 3),
      target_ram_limit_bytes: isMicro ? 64 * 1024 : 512 * 1024 ** 2,
      app_installer: null,
      enabled_modules: isMicro ? [] : enabledModules,
      packages: exportablePackages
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
        })),
      include_prebuilt_indexes: !isMicro && includeIndexes && enabledModules.includes("full_text_search"),
      include_personal_vault: includeVault,
      estimated_vault_bytes: isMicro ? 256 * 1024 : 2 * 1024 ** 2,
      include_learn_progress: !isMicro && includeLearn,
      estimated_learn_bytes: 512 * 1024,
    };
  }

  async function refreshPreview() {
    try {
      preview = await invoke("preview_porter_budget", { selection: buildSelectionPayload() });
    } catch (err) {
      status = String(err);
    }
  }

  async function browseExportDir() {
    const picked = await pickDirectory("Select Destination USB / Export Folder", exportDir);
    if (picked) exportDir = picked;
  }

  async function browseImportDir() {
    const picked = await pickDirectory("Select ARK Porter Backup Folder", importDir);
    if (picked) importDir = picked;
  }

  async function browseMicroOutput() {
    const picked = await pickSaveFile(
      "Save ESP32 .arkmicro Knowledge Pack",
      "ark-pack.arkmicro",
      "ARK Micro Pack",
      ["arkmicro"],
    );
    if (picked) microOut = picked;
  }

  async function exportUsb() {
    if (!exportDir.trim()) {
      status = "Please enter the destination USB drive or folder path.";
      return;
    }
    try {
      const man = await invoke<{ total_bundle_bytes: number }>("export_porter_bundle", {
        selection: buildSelectionPayload(),
        destDir: exportDir.trim(),
        enforceBudget: true,
      });
      status = `Bundle exported (${fmt(man.total_bundle_bytes)}) to ${exportDir}.`;
    } catch (err) {
      status = String(err);
    }
  }

  async function startWifi() {
    if (!exportDir.trim()) {
      status = "Pick a folder path first to stage the files for Wi-Fi sharing.";
      return;
    }
    try {
      await exportUsb();
      lanSession = await invoke("start_porter_lan_server", {
        bundleDir: exportDir.trim(),
        bindAddr: "0.0.0.0:0",
      });
      await onRefreshEngine();
      status = "Wi-Fi transfer is live! Open the link below on your other device.";
    } catch (err) {
      status = String(err);
    }
  }

  async function stopWifi() {
    await invoke("stop_porter_lan_server");
    lanSession = null;
    await onRefreshEngine();
  }

  async function compileMicro() {
    if (!microOut.trim()) {
      status = "Enter an output file path like D:/ark.arkmicro.";
      return;
    }
    try {
      const rep = await invoke<{ entry_count: number; final_file_bytes: number; crc32_hex: string }>(
        "compile_esp32_arkmicro",
        {
          packageIds: selectedPkgIds,
          includeVault,
          sdBudgetBytes: Math.round(microMib * 1024 ** 2),
          outputPath: microOut.trim(),
        },
      );
      status = `Compiled ${rep.entry_count} articles (${fmt(rep.final_file_bytes)}, CRC32 ${rep.crc32_hex})`;
      const eink = await invoke<{ title: string; page_text: string; total_pages: number }>(
        "preview_esp32_eink_page",
        {
          arkmicroPath: microOut.trim(),
          key: "Welcome to ARK Ecosystem",
          cols: 36,
          rows: 8,
          pageIndex: 0,
        },
      );
      microEinkText = `[${eink.title}]\n${eink.page_text}`;
    } catch (err) {
      status = String(err);
    }
  }

  async function receiveUsb() {
    if (!importDir.trim()) return;
    try {
      const rep = await invoke<{ copied_files: number; skipped_identical_files: number }>(
        "import_porter_bundle",
        { bundleDir: importDir.trim() },
      );
      await onRefreshEngine();
      status = `Imported ${rep.copied_files} file(s) (${rep.skipped_identical_files} already matched by SHA-256).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function receiveWifi() {
    if (!pullUrl.trim()) return;
    try {
      const rep = await invoke<{ copied_files: number; skipped_identical_files: number }>(
        "pull_porter_lan_bundle",
        { pairingUrl: pullUrl.trim() },
      );
      await onRefreshEngine();
      status = `Downloaded ${rep.copied_files} file(s) over Wi-Fi.`;
    } catch (err) {
      status = String(err);
    }
  }

  $effect(() => {
    void refreshPreview();
  });
</script>

<div class="porter-page">
  <header class="porter-hero">
    <div>
      <h2>ARK Porter — Move Your Knowledge Anywhere</h2>
      <p>Pack your notes, downloaded archives, and lessons to carry them on a USB stick, phone, second PC, or ESP32 — zero internet required.</p>
    </div>

    <div class="mode-switch">
      <button
        type="button"
        class={["ms-btn", flowMode === "send" && "active"]}
        onclick={() => (flowMode = "send")}
      >
        <ArkIcon name="act-export" size={14} {motionTier} />
        Send from This PC
      </button>
      <button
        type="button"
        class={["ms-btn", flowMode === "receive" && "active"]}
        onclick={() => (flowMode = "receive")}
      >
        <ArkIcon name="act-import" size={14} {motionTier} />
        Receive on This PC
      </button>
    </div>
  </header>

  {#if flowMode === "send"}
    <div class="stepper">
      {#each [
        { num: 1, label: "1. Choose Device" },
        { num: 2, label: "2. Pick Content" },
        { num: 3, label: "3. Transfer" },
      ] as s}
        <button
          type="button"
          class={["step-pill", wizardStep === s.num && "active", wizardStep > s.num && "done"]}
          onclick={() => (wizardStep = s.num as 1 | 2 | 3)}
        >
          {s.label}
        </button>
      {/each}
    </div>

    {#if wizardStep === 1}
      <section class="panel">
        <strong>Where are you copying ARK?</strong>
        <div class="dev-grid">
          {#each DEVICES as d}
            <button
              type="button"
              class={["dev-card", targetDevice === d.id && "active"]}
              onclick={() => {
                targetDevice = d.id;
                if (d.id !== "esp32_micro") limitGib = d.defGib;
                void refreshPreview();
              }}
            >
              <ArkIcon name={d.icon} size={22} {motionTier} />
              <div>
                <strong>{d.label}</strong>
                <span>{d.sub}</span>
              </div>
            </button>
          {/each}
        </div>

        <div class="step-footer">
          <span class="hint">
            {#if hardware}This PC has {fmt(hardware.free_disk_bytes)} free.{/if}
          </span>
          <button type="button" class="ark-btn-primary" onclick={() => (wizardStep = 2)}>
            Next: Pick What to Pack →
          </button>
        </div>
      </section>
    {:else if wizardStep === 2}
      <section class="panel">
        <div class="slider-row">
          {#if targetDevice === "esp32_micro"}
            <span>SD Card Limit: <b>{microMib} MiB</b></span>
            <input type="range" min="4" max="512" step="4" bind:value={microMib} oninput={refreshPreview} style="flex:1" />
          {:else}
            <span>Destination Space Limit: <b>{limitGib} GiB</b></span>
            <input type="range" min="2" max="128" step="1" bind:value={limitGib} oninput={refreshPreview} style="flex:1" />
          {/if}
        </div>

        {#if preview}
          <div class="seg-track">
            <div class="seg seg-arch" style="width: {Math.min(100, (preview.archives_bytes / Math.max(1, preview.storage_meter.limit_bytes)) * 100)}%"></div>
            <div class="seg seg-idx" style="width: {Math.min(100, (preview.indexes_bytes / Math.max(1, preview.storage_meter.limit_bytes)) * 100)}%"></div>
            <div class="seg seg-vault" style="width: {Math.min(100, (preview.personal_data_bytes / Math.max(1, preview.storage_meter.limit_bytes)) * 100)}%"></div>
          </div>
          <div class="meter-meta">
            <span>Total packed: <b>{fmt(preview.total_bundle_bytes)}</b> / {fmt(preview.storage_meter.limit_bytes)}</span>
            <span class="ark-mono" style="color: {preview.fits_target ? 'var(--ark-ok)' : 'var(--ark-danger)'}">
              {preview.fits_target ? "FITS ✓" : "TOO LARGE !"}
            </span>
          </div>
        {/if}

        <div class="checks-list">
          <label class="chk-row">
            <input type="checkbox" bind:checked={includeVault} onchange={refreshPreview} />
            <span>Personal Notes &amp; Web Clips (Vault)</span>
          </label>
          {#if targetDevice !== "esp32_micro"}
            <label class="chk-row">
              <input type="checkbox" bind:checked={includeLearn} onchange={refreshPreview} />
              <span>Flashcards &amp; Course Progress</span>
            </label>
            <label class="chk-row">
              <input type="checkbox" bind:checked={includeIndexes} onchange={refreshPreview} />
              <span>Include Prebuilt Search Indexes (faster instant search on phones)</span>
            </label>
          {/if}

          {#each exportablePackages as pkg}
            <label class="chk-row">
              <input
                type="checkbox"
                checked={selectedPkgIds.includes(pkg.id)}
                onchange={() => {
                  selectedPkgIds = selectedPkgIds.includes(pkg.id)
                    ? selectedPkgIds.filter((x) => x !== pkg.id)
                    : [...selectedPkgIds, pkg.id];
                  void refreshPreview();
                }}
              />
              <span style="flex:1">{pkg.display_name}</span>
              <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">{fmt(pkg.archive_bytes)}</span>
            </label>
          {/each}
        </div>

        <div class="step-footer">
          <button type="button" class="ark-btn" onclick={() => (wizardStep = 1)}>← Back</button>
          <button type="button" class="ark-btn-primary" onclick={() => (wizardStep = 3)}>
            Next: Transfer →
          </button>
        </div>
      </section>
    {:else}
      <section class="panel">
        {#if targetDevice === "esp32_micro"}
          <strong>Compile Compact .arkmicro File for ESP32 / E-Ink</strong>
          <div class="row">
            <input bind:value={microOut} placeholder="Output path (e.g. D:/ark.arkmicro)" style="flex:1" />
            <button type="button" class="ark-btn" onclick={browseMicroOutput}>Browse…</button>
            <button type="button" class="ark-btn-primary" onclick={compileMicro}>
              Compile .arkmicro
            </button>
          </div>
          {#if microEinkText}
            <pre class="eink-screen ark-mono">{microEinkText}</pre>
          {/if}
        {:else}
          <strong>Export to Folder / USB Stick or Share over Local Wi-Fi</strong>
          <div class="row">
            <input bind:value={exportDir} placeholder="USB drive or destination folder path…" style="flex:1" />
            <button type="button" class="ark-btn" onclick={browseExportDir}>Browse…</button>
            <button type="button" class="ark-btn" onclick={exportUsb}>
              <ArkIcon name="act-export" size={14} {motionTier} />
              Save to USB / Folder
            </button>
            <button type="button" class="ark-btn-primary" onclick={startWifi}>
              <ArkIcon name="act-qr" size={14} {motionTier} />
              Share over Wi-Fi
            </button>
          </div>

          {#if lanSession}
            <div class="lan-box">
              <div style="display:flex;align-items:center;gap:12px">
                <ArkLottie name="special-porter-transfer" size={56} loop={true} {motionTier} />
                <div>
                  <strong>Open this link on your phone / other PC (same Wi-Fi):</strong>
                  <div class="ark-mono" style="font-size:12.5px;margin-top:3px">{lanSession.pairing_url}</div>
                </div>
              </div>
              <div style="display:flex;gap:6px">
                <button type="button" class="ark-btn" onclick={() => navigator.clipboard.writeText(lanSession!.pairing_url)}>
                  Copy Link
                </button>
                <button type="button" class="ark-btn" onclick={stopWifi}>Stop Sharing</button>
              </div>
            </div>
          {/if}
        {/if}

        <div class="step-footer">
          <button type="button" class="ark-btn" onclick={() => (wizardStep = 2)}>← Back</button>
        </div>
      </section>
    {/if}
  {:else}
    <section class="panel">
      <strong>Import a Backup Folder / USB Bundle</strong>
      <p class="hint">Select a folder created by ARK Porter. Identical files are skipped automatically using SHA-256 checksums.</p>
      <div class="row">
        <input bind:value={importDir} placeholder="Path to USB / backup folder…" style="flex:1" />
        <button type="button" class="ark-btn" onclick={browseImportDir}>Browse…</button>
        <button type="button" class="ark-btn-primary" onclick={receiveUsb}>
          Import from Folder
        </button>
      </div>
    </section>

    <section class="panel">
      <strong>Receive Directly over Local Wi-Fi</strong>
      <p class="hint">Paste the pairing link shown on the sending computer’s ARK Porter screen.</p>
      <div class="row">
        <input bind:value={pullUrl} placeholder="http://192.168.x.x:port/pair/token" style="flex:1" />
        <button type="button" class="ark-btn-primary" onclick={receiveWifi}>
          Pull over Wi-Fi
        </button>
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
    padding: 18px 22px;
    display: grid;
    gap: 14px;
    align-content: start;
    max-width: 860px;
  }
  .porter-hero {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 12px;
    flex-wrap: wrap;
  }
  .porter-hero h2 {
    margin: 0;
    font-size: 19px;
  }
  .porter-hero p {
    margin: 3px 0 0;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
  }
  .mode-switch {
    display: inline-flex;
    padding: 3px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    gap: 3px;
  }
  .ms-btn {
    padding: 6px 12px;
    font-size: 12px;
    border-radius: 5px;
  }
  .ms-btn.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .stepper {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .step-pill {
    padding: 6px 13px;
    border-radius: 99px;
    font-size: 12px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
  }
  .step-pill.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 650;
  }
  .step-pill.done {
    border-color: var(--ark-ok);
    color: var(--ark-ok);
  }
  .panel {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 16px 18px;
    display: grid;
    gap: 12px;
  }
  .dev-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(175px, 1fr));
    gap: 9px;
  }
  .dev-card {
    text-align: left;
    padding: 12px 13px;
    background: var(--ark-bg-card);
    border: 1.5px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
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
  .slider-row,
  .meter-meta,
  .step-footer,
  .row,
  .lan-box {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .seg-track {
    height: 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: 99px;
    overflow: hidden;
    display: flex;
  }
  .seg {
    height: 100%;
  }
  .seg-arch { background: var(--ark-ok); }
  .seg-idx { background: var(--ark-warn); }
  .seg-vault { background: var(--ark-ink-muted); }
  .checks-list {
    display: grid;
    gap: 6px;
  }
  .chk-row {
    display: flex;
    align-items: center;
    gap: 9px;
    padding: 8px 11px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12.5px;
    cursor: pointer;
  }
  .hint {
    margin: 0;
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .lan-box {
    padding: 11px 13px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-ok);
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
    max-width: 380px;
  }
  .status-bar {
    padding: 9px 13px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    font-size: 12.5px;
  }
</style>
