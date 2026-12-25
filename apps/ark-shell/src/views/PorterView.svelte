<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import type { InstalledPackageRecord, MotionTier, OptionalModuleId } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    installed: InstalledPackageRecord[];
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { installed, motionTier, onRefreshEngine }: Props = $props();

  type TargetDeviceClass = "mobile_android" | "mobile_ios" | "usb_portable" | "desktop" | "esp32_micro";

  const DEVICES: { id: TargetDeviceClass; label: string; sub: string; icon: string; defGib: number }[] = [
    { id: "mobile_android", label: "Android Phone", sub: ".apk + Modules + Data", icon: "dev-mobile", defGib: 16 },
    { id: "mobile_ios", label: "iOS / iPadOS", sub: "Mobile Knowledge Sync", icon: "dev-mobile", defGib: 16 },
    { id: "usb_portable", label: "USB / SD Drive", sub: "Self-Seeding Ark Stick", icon: "dev-usb", defGib: 32 },
    { id: "desktop", label: "Desktop PC", sub: "Win / macOS / Linux", icon: "dev-desktop", defGib: 64 },
    { id: "esp32_micro", label: "ESP32 Micro", sub: "#![no_std] .arkmicro", icon: "dev-esp32", defGib: 0.125 },
  ];

  let targetDevice = $state<TargetDeviceClass>("mobile_android");
  let limitGib = $state(16);
  let includeInstaller = $state(true);
  let installerPath = $state("");
  let includeIndexes = $state(true);
  let includeVault = $state(true);
  let includeLearn = $state(true);
  let selectedPkgIds = $state<string[]>([]);
  let enabledModules = $state<OptionalModuleId[]>([
    "full_text_search",
    "personal_vault",
    "learn_flashcards",
    "offline_toolbox",
  ]);

  let preview = $state<{
    total_bundle_bytes: number;
    estimated_target_ram_bytes: number;
    storage_meter: { utilization_permille: number; within_budget: boolean };
    ram_meter: { utilization_permille: number; within_budget: boolean };
    fits_target: boolean;
    warnings: string[];
  } | null>(null);

  let exportDir = $state("");
  let importDir = $state("");
  let lanSession = $state<{ pairing_url: string; manifest_url: string; pairing_token: string } | null>(null);
  let pullUrl = $state("");

  // ESP32 .arkmicro compiler & simulator
  let microOut = $state("");
  let microMib = $state(32);
  let microPreviewKey = $state("Welcome to ARK Ecosystem");
  let microEinkText = $state("");
  let status = $state<string | null>(null);

  function fmt(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.max(1, Math.round(b / 1024))} KiB`;
  }

  function buildSelectionPayload() {
    const pkgs = installed
      .filter((p) => p.id !== "ark:pkg:user.vault" && selectedPkgIds.includes(p.id))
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
      target_storage_limit_bytes: Math.round(limitGib * 1024 ** 3),
      target_ram_limit_bytes: targetDevice === "esp32_micro" ? 64 * 1024 : 512 * 1024 ** 2,
      app_installer: includeInstaller
        ? {
            target_class: targetDevice,
            file_name:
              targetDevice === "mobile_android" ? "ark-android-arm64.apk" : "ark-portable-installer.bin",
            version: "0.1.0",
            size_bytes: installerPath.trim() ? 10 * 1024 ** 2 : 9 * 1024 ** 2,
            source_path: installerPath.trim() || null,
          }
        : null,
      enabled_modules: enabledModules,
      packages: pkgs,
      include_prebuilt_indexes: includeIndexes,
      include_personal_vault: includeVault,
      estimated_vault_bytes: 2 * 1024 ** 2,
      include_learn_progress: includeLearn,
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
    if (!exportDir.trim()) return;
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
    if (!exportDir.trim()) return;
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
    if (!microOut.trim()) return;
    try {
      const rep = await invoke<{ entry_count: number; final_file_bytes: number; crc32_hex: string }>(
        "compile_esp32_arkmicro",
        {
          packageIds: selectedPkgIds,
          includeVault: true,
          sdBudgetBytes: Math.round(microMib * 1024 ** 2),
          outputPath: microOut.trim(),
        },
      );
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
</script>

<div class="porter-page">
  <section class="panel">
    <strong>1. Select Target Device &amp; Resource Limit Bar</strong>
    <div class="dev-grid">
      {#each DEVICES as d}
        <button
          type="button"
          class={["dev-card", targetDevice === d.id && "active"]}
          onclick={() => {
            targetDevice = d.id;
            limitGib = d.defGib;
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

    <div class="bar-config">
      <label style="display:flex;align-items:center;gap:8px">
        Target Storage Bar: <b>{limitGib >= 1 ? `${limitGib} GiB` : `${Math.round(limitGib * 1024)} MiB`}</b>
        <input
          type="range"
          min="0.125"
          max="128"
          step="0.125"
          bind:value={limitGib}
          oninput={refreshPreview}
        />
      </label>

      {#if preview}
        <div class="target-meter">
          <div class="meter-head">
            <span>Projected Bundle: <b>{fmt(preview.total_bundle_bytes)}</b></span>
            <span class="ark-mono" style="color: {preview.fits_target ? 'var(--ark-ok)' : 'var(--ark-danger)'}">
              {(preview.storage_meter.utilization_permille / 10).toFixed(1)}% · {preview.fits_target ? "FITS TARGET" : "OVER LIMIT"}
            </span>
          </div>
          <div class="track">
            <div
              class={["fill", !preview.fits_target && "over"]}
              style="width: {Math.min(100, preview.storage_meter.utilization_permille / 10)}%"
            ></div>
          </div>
        </div>
      {/if}
    </div>

    <div class="checks">
      <label class="chk">
        <input type="checkbox" bind:checked={includeInstaller} onchange={refreshPreview} />
        Bundle ARK Program Installer (.apk / binary)
      </label>
      <label class="chk">
        <input type="checkbox" bind:checked={includeIndexes} onchange={refreshPreview} />
        Pre-built .arkidx Search Indexes (saves phone battery)
      </label>
      <label class="chk">
        <input type="checkbox" bind:checked={includeVault} onchange={refreshPreview} />
        Personal Markdown Vault &amp; Web Clips
      </label>
      <label class="chk">
        <input type="checkbox" bind:checked={includeLearn} onchange={refreshPreview} />
        FSRS Flashcards &amp; Offline Courses
      </label>
    </div>

    {#if includeInstaller}
      <input
        bind:value={installerPath}
        placeholder="Optional path to cached ARK installer (.apk / .exe / .AppImage) to embed in bundle…"
      />
    {/if}
  </section>

  {#if targetDevice === "esp32_micro"}
    <section class="panel">
      <div style="display:flex;align-items:center;gap:8px">
        <ArkIcon name="dev-esp32" size={18} {motionTier} />
        <strong>ESP32 #![no_std] .arkmicro Compiler &amp; E-Ink Simulator</strong>
      </div>
      <div class="row">
        <label>
          SD Budget: <b>{microMib} MiB</b>
          <input type="range" min="1" max="512" bind:value={microMib} />
        </label>
        <input bind:value={microOut} placeholder="Output .arkmicro file path (e.g. D:/ark.arkmicro)" style="flex:1" />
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
      <strong>2. Transfer via USB / SD Folder or Local Wi-Fi Pairing</strong>
      <div class="row">
        <input bind:value={exportDir} placeholder="Export folder / USB stick path…" style="flex:1" />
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
            <div class="ark-mono" style="font-size:12.5px;margin-top:3px">{lanSession.pairing_url}</div>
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
        <input bind:value={pullUrl} placeholder="http://192.168.x.x:port/pair/token" style="flex:1" />
        <button type="button" class="ark-btn" onclick={pullOverLan}>Pull Wi-Fi</button>
      </div>
    </section>
  {/if}

  {#if status}
    <small style="color:var(--ark-ink-muted)">{status}</small>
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
  .dev-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(165px, 1fr));
    gap: 8px;
  }
  .dev-card {
    text-align: left;
    padding: 10px 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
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
  .target-meter {
    display: grid;
    gap: 5px;
    margin-top: 8px;
    font-size: 12.5px;
  }
  .meter-head,
  .lan-box {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .track {
    height: 10px;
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
  .checks,
  .row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }
  .chk {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 5px 10px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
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
    max-width: 380px;
  }
</style>
