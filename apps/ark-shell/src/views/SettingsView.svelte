<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { pickDirectory } from "../lib/dialogs";
  import { BUILTIN_THEMES, themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    DockPosition,
    EngineSnapshot,
    MotionTier,
    ReaderFontFamily,
    ReleaseUpdateCheckReport,
    ResourceMode,
    WorkspaceStorageInfo,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";
  import SidebarResizer from "../components/SidebarResizer.svelte";

  interface Props {
    snapshot: EngineSnapshot | null;
    motionTier: MotionTier;
    onSetResourceMode: (mode: ResourceMode) => void;
    onRefreshEngine?: () => Promise<void>;
  }

  let { snapshot, motionTier, onSetResourceMode, onRefreshEngine }: Props = $props();

  type SettingsSection =
    | "storage"
    | "appearance"
    | "reading"
    | "performance"
    | "advanced"
    | "about";
  let section = $state<SettingsSection>("appearance");

  let storageInfo = $state<WorkspaceStorageInfo | null>(null);
  let targetFolderInput = $state("");
  let migrateExisting = $state(true);
  let switchingFolder = $state(false);
  let sidebarWidth = $state(
    Math.min(360, Math.max(195, Number(typeof localStorage !== "undefined" ? localStorage.getItem("ark.sidebar.settings") : 0) || 235)),
  );

  let dotfileText = $state("");
  let feedback = $state<string | null>(null);
  let checkingRelease = $state(false);
  let releaseReport = $state<ReleaseUpdateCheckReport | null>(null);

  function storageModeLabel(info: WorkspaceStorageInfo): string {
    if (info.is_custom || info.storage_mode === "custom_external") return "Custom External Folder";
    if (info.storage_mode === "portable_usb") return "Portable USB Drive Mode (ark-portable)";
    if (info.storage_mode === "dev_workspace") return "Developer Workspace Folder";
    return "Standard OS User Data Folder";
  }

  async function checkForMajorUpdates() {
    checkingRelease = true;
    feedback = null;
    try {
      releaseReport = await invoke<ReleaseUpdateCheckReport>("check_app_release_update", {
        repoSlug: null,
      });
    } catch (err) {
      feedback = `Update check failed: ${String(err)}`;
    } finally {
      checkingRelease = false;
    }
  }

  const SECTIONS: { id: SettingsSection; label: string; desc: string; icon: string }[] = [
    {
      id: "storage",
      label: "Storage & Folder",
      desc: "Keep ALL data in any custom folder",
      icon: "res-disk",
    },
    {
      id: "appearance",
      label: "Appearance",
      desc: "Color theme, layout style & sidebar",
      icon: "ui-theme-light",
    },
    {
      id: "reading",
      label: "Reading Comfort",
      desc: "Book font, text size & page width",
      icon: "src-book",
    },
    {
      id: "performance",
      label: "Speed & Battery",
      desc: "Power saving, animations & startup",
      icon: "mode-balanced",
    },
    {
      id: "advanced",
      label: "Advanced & Tiling",
      desc: "Window borders, Waybar & JSON themes",
      icon: "dev-desktop",
    },
    {
      id: "about",
      label: "About ARK",
      desc: "Version & legal notice",
      icon: "nav-library",
    },
  ];

  function fmtDisk(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(1)} GiB`;
    return `${Math.round(b / 1024 ** 2)} MiB`;
  }

  async function loadStorageInfo() {
    try {
      storageInfo = await invoke<WorkspaceStorageInfo>("get_workspace_storage_info");
      if (!targetFolderInput) {
        targetFolderInput = storageInfo.current_data_dir;
      }
    } catch {}
  }

  async function browseWorkspaceFolder() {
    const picked = await pickDirectory(
      "Choose Portable ARK Workspace Folder",
      targetFolderInput || storageInfo?.current_data_dir,
    );
    if (picked) {
      targetFolderInput = picked;
    }
  }

  async function applyNewWorkspaceFolder() {
    const target = targetFolderInput.trim();
    if (!target) return;
    switchingFolder = true;
    feedback = "Switching workspace folder and syncing portable config…";
    try {
      await invoke("switch_workspace_data_dir", {
        newDir: target,
        migrateExisting,
      });
      await loadStorageInfo();
      await themeStore.hydrateFromPortableConfig();
      await workspaceStore.hydrateFromPortableConfig();
      if (onRefreshEngine) await onRefreshEngine();
      feedback = `All ARK data, settings, notes, packages, and lessons now live in: ${target}`;
    } catch (err) {
      feedback = `Could not switch folder: ${String(err)}`;
    } finally {
      switchingFolder = false;
    }
  }

  $effect(() => {
    void loadStorageInfo();
  });

  function exportDotfile() {
    dotfileText = themeStore.exportDotfileJson();
    void navigator.clipboard.writeText(dotfileText).catch(() => {});
    feedback = "Theme JSON copied to your clipboard.";
  }

  function applyDotfile() {
    if (!dotfileText.trim()) return;
    try {
      themeStore.importDotfileJson(dotfileText);
      feedback = `Applied custom theme "${themeStore.activePalette.name}".`;
    } catch (err) {
      feedback = `Could not parse JSON: ${String(err)}`;
    }
  }
</script>

<div class="settings-shell" style="--sidebar-w: {sidebarWidth}px;">
  <aside class="settings-nav">
    <div class="nav-heading">Settings</div>
    {#each SECTIONS as item}
      <button
        type="button"
        class={["nav-tab", section === item.id && "active"]}
        onclick={() => (section = item.id)}
      >
        <ArkIcon name={item.icon} size={17} {motionTier} />
        <div class="nav-txt">
          <strong>{item.label}</strong>
          <span>{item.desc}</span>
        </div>
      </button>
    {/each}

    <div class="nav-footer">
      <button
        type="button"
        class="ark-btn"
        style="width:100%;justify-content:center;font-size:12px"
        onclick={() => {
          themeStore.resetDefaults();
          feedback = "Restored default appearance and reading settings.";
        }}
      >
        Reset All to Default
      </button>
    </div>
  </aside>

  <SidebarResizer
    width={sidebarWidth}
    minWidth={195}
    maxWidth={360}
    defaultWidth={235}
    storageKey="ark.sidebar.settings"
    label="Resize settings navigation"
    onResize={(w) => (sidebarWidth = w)}
  />

  <div class="settings-content">
    {#if section === "storage"}
      <header class="sec-header">
        <h2>Portable Workspace Folder</h2>
        <p>Everything you create or download — notes, nested folders, Wikipedia archives, offline maps, flashcards, themes, and settings — lives inside ONE folder of your choice.</p>
      </header>

      <section class="group-card">
        <div class="group-title">
          <strong>Active Data Directory</strong>
          <span>Move or copy this folder anywhere (external SSD, NAS, another PC) and point ARK to it.</span>
        </div>

        {#if storageInfo}
          <div class="stat-pill">
            <span>Currently Active ({storageModeLabel(storageInfo)})</span>
            <strong class="ark-mono" style="word-break:break-all;font-size:12.5px">
              {storageInfo.current_data_dir}
            </strong>
            <span class="ark-mono">Free space on drive: {fmtDisk(storageInfo.free_disk_bytes)}</span>
          </div>
        {/if}

        <div style="display:grid;gap:8px">
          <label for="ark-workspace-dir-input" style="font-size:12.5px;font-weight:600">
            New External Folder Path
          </label>
          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <input
              id="ark-workspace-dir-input"
              bind:value={targetFolderInput}
              class="ark-mono"
              placeholder="e.g. D:\MyARK or E:\Portable\ARK-Data"
              style="flex:1;min-width:240px"
            />
            <button
              type="button"
              class="ark-btn"
              onclick={browseWorkspaceFolder}
            >
              Browse…
            </button>
            <button
              type="button"
              class="ark-btn-primary"
              disabled={switchingFolder}
              onclick={applyNewWorkspaceFolder}
            >
              {switchingFolder ? "Switching…" : "Use This Folder"}
            </button>
          </div>
        </div>

        <label class="toggle-row">
          <div>
            <strong>Copy my existing notes, packages, lessons &amp; settings into the new folder</strong>
            <span>Uncheck if you are pointing ARK to a folder that already contains an ARK workspace.</span>
          </div>
          <input type="checkbox" bind:checked={migrateExisting} />
        </label>

        <div style="font-size:11.5px;color:var(--ark-ink-muted);line-height:1.5">
          Inside this folder ARK stores: <code>vault/</code> (notes &amp; nested folders), <code>packages/</code> (downloaded wikis &amp; maps), <code>indexes/</code> (search &amp; graph), <code>catalogs/</code> (mirror registry), and <code>config/</code> (themes &amp; tab layout).
        </div>
      </section>
    {:else if section === "appearance"}
      <header class="sec-header">
        <h2>Appearance &amp; Workspace Style</h2>
        <p>Choose how ARK looks and how clean or detailed you want the interface to feel.</p>
      </header>

      <section class="group-card">
        <div class="group-title">
          <strong>1. Interface Style</strong>
          <span>Switch anytime with one click — your notes and books stay untouched.</span>
        </div>

        <div class="choice-grid">
          <button
            type="button"
            class={["choice-card", themeStore.config.profile === "everyday" && "selected"]}
            onclick={() => themeStore.setProfile("everyday")}
          >
            <div class="choice-head">
              <ArkIcon name="ui-theme-light" size={20} {motionTier} />
              <span class="rec-tag">Recommended</span>
            </div>
            <strong>Simple &amp; Calm</strong>
            <p>Clean top bar, soft rounded corners, and zero technical clutter for everyday reading and notes.</p>
          </button>

          <button
            type="button"
            class={["choice-card", themeStore.config.profile === "operator" && "selected"]}
            onclick={() => themeStore.setProfile("operator")}
          >
            <div class="choice-head">
              <ArkIcon name="dev-desktop" size={20} {motionTier} />
              <span class="pro-tag ark-mono">PRO</span>
            </div>
            <strong>Pro Tiling (Linux Style)</strong>
            <p>Crisp borders, 4 virtual desktops [1..4] in the top bar, and live RAM/Disk indicators.</p>
          </button>
        </div>
      </section>

      <section class="group-card">
        <div class="group-title">
          <strong>2. Color Theme</strong>
          <span>Warm paper for daytime reading or low-glare dark palettes for night work.</span>
        </div>

        <div class="themes-gallery">
          {#each BUILTIN_THEMES as th}
            <button
              type="button"
              class={["theme-tile", themeStore.config.themeId === th.id && "selected"]}
              onclick={() => themeStore.setTheme(th.id)}
            >
              <div
                class="mini-window"
                style="background:{th.bg};border-color:{th.lineStrong};color:{th.ink}"
              >
                <div class="mini-top" style="background:{th.bgElev};border-color:{th.line}">
                  <span style="background:{th.accent}"></span>
                  <span style="background:{th.ok}"></span>
                </div>
                <div class="mini-card" style="background:{th.bgCard};border-color:{th.line}">
                  <div class="mini-line" style="background:{th.ink}"></div>
                  <div class="mini-line short" style="background:{th.inkMuted}"></div>
                </div>
              </div>
              <div class="theme-meta">
                <strong>{th.name}</strong>
                <span>{th.isDark ? "Dark" : "Light"}</span>
              </div>
            </button>
          {/each}
        </div>
      </section>

      <section class="group-card">
        <div class="group-title">
          <strong>3. Main Navigation Bar Position</strong>
          <span>Place your main app icons where they feel most natural.</span>
        </div>

        <div class="pill-choices">
          {#each [
            { id: "left", label: "Left Sidebar" },
            { id: "bottom", label: "Bottom Dock" },
            { id: "top", label: "Top Bar" },
            { id: "hidden", label: "Hidden (Ctrl+K Only)" },
          ] as pos}
            <button
              type="button"
              class={["opt-pill", themeStore.config.dockPosition === pos.id && "selected"]}
              onclick={() => themeStore.setDockPosition(pos.id as DockPosition)}
            >
              {pos.label}
            </button>
          {/each}
        </div>
      </section>
    {:else if section === "reading"}
      <header class="sec-header">
        <h2>Reading Comfort</h2>
        <p>Customize how Wikipedia articles, books, and Markdown notes look on screen.</p>
      </header>

      <section class="group-card">
        <div class="group-title">
          <strong>Article Font Style</strong>
        </div>
        <div class="choice-grid three">
          {#each [
            { id: "sans", title: "Clean Sans", sample: "Modern & crisp for everyday study" },
            { id: "serif", title: "Book Serif", sample: "Classic printed encyclopedia feel" },
            { id: "mono", title: "Developer Mono", sample: "Fixed-width technical documentation" },
          ] as f}
            <button
              type="button"
              class={["choice-card", themeStore.config.readerFont === f.id && "selected"]}
              onclick={() => themeStore.setReaderFont(f.id as ReaderFontFamily)}
            >
              <strong>{f.title}</strong>
              <p>{f.sample}</p>
            </button>
          {/each}
        </div>

        <div class="two-sliders">
          <div class="friendly-slider">
            <div class="sl-head">
              <strong>Text Size</strong>
              <span>{themeStore.config.readerFontSizePx} px</span>
            </div>
            <input
              type="range"
              min="13"
              max="22"
              bind:value={themeStore.config.readerFontSizePx}
              oninput={() => themeStore.persistAndApply()}
            />
            <div class="sl-marks">
              <span>Compact</span>
              <span>Comfortable</span>
              <span>Large</span>
            </div>
          </div>

          <div class="friendly-slider">
            <div class="sl-head">
              <strong>Page Column Width</strong>
              <span>{themeStore.config.readerMaxWidthCh} characters</span>
            </div>
            <input
              type="range"
              min="52"
              max="96"
              bind:value={themeStore.config.readerMaxWidthCh}
              oninput={() => themeStore.persistAndApply()}
            />
            <div class="sl-marks">
              <span>Focused Book</span>
              <span>Balanced</span>
              <span>Wide Screen</span>
            </div>
          </div>
        </div>
      </section>

      <section class="group-card">
        <div class="group-title">
          <strong>Live Reading Preview</strong>
        </div>
        <div class="live-book-preview">
          <h3>The Library of Alexandria &amp; Offline Knowledge</h3>
          <p>
            Adjust the controls above to find your ideal reading rhythm. Comfortable line lengths and warm contrast let you read technical manuals, encyclopedias, and personal notes for hours without eye fatigue.
          </p>
        </div>
      </section>
    {:else if section === "performance"}
      <header class="sec-header">
        <h2>Speed, Battery &amp; Startup</h2>
        <p>Control how much memory ARK uses and whether icon animations are active.</p>
      </header>

      <section class="group-card">
        <div class="group-title">
          <strong>Power &amp; Animation Mode</strong>
          <span>Automatically adapts RAM cache limits and icon animations.</span>
        </div>

        <div class="choice-grid three">
          {#each [
            {
              id: "eco",
              title: "Battery Saver",
              desc: "Lowest RAM use (128 MB) and static icons to save laptop or phone battery.",
              icon: "mode-eco",
            },
            {
              id: "balanced",
              title: "Balanced (Default)",
              desc: "Fast search and smooth essential animations with modest memory use.",
              icon: "mode-balanced",
            },
            {
              id: "performance",
              title: "Maximum Speed",
              desc: "Full 60fps tactile icon animations and instant multi-archive caching.",
              icon: "mode-performance",
            },
          ] as p}
            <button
              type="button"
              class={["choice-card", snapshot?.resource_mode === p.id && "selected"]}
              onclick={() => onSetResourceMode(p.id as ResourceMode)}
            >
              <ArkIcon name={p.icon} size={20} {motionTier} />
              <strong>{p.title}</strong>
              <p>{p.desc}</p>
            </button>
          {/each}
        </div>
      </section>

      <section class="group-card">
        <div class="group-title">
          <strong>Startup Behavior</strong>
        </div>

        <label class="toggle-row">
          <div>
            <strong>Automatically reopen my last tabs on startup</strong>
            <span>When turned off, ARK starts cleanly on the Home Bridge and asks if you want to restore tabs.</span>
          </div>
          <input
            type="checkbox"
            bind:checked={themeStore.config.autoRestoreSession}
            onchange={() => themeStore.persistAndApply()}
          />
        </label>
      </section>
    {:else if section === "advanced"}
      <header class="sec-header">
        <h2>Advanced Window &amp; Tiling Controls</h2>
        <p>Fine-grained geometry sliders, top bar indicators, and custom JSON theme files for power users.</p>
      </header>

      <section class="group-card">
        <div class="group-title">
          <strong>Window &amp; Split-Tile Geometry</strong>
        </div>

        <div class="three-sliders">
          <label class="friendly-slider">
            <div class="sl-head">
              <strong>Corner Rounding</strong>
              <span>{themeStore.config.radiusPx}px</span>
            </div>
            <input
              type="range"
              min="0"
              max="18"
              bind:value={themeStore.config.radiusPx}
              oninput={() => themeStore.persistAndApply()}
            />
          </label>

          <label class="friendly-slider">
            <div class="sl-head">
              <strong>Gap Between Split Tiles</strong>
              <span>{themeStore.config.tileGapPx}px</span>
            </div>
            <input
              type="range"
              min="0"
              max="16"
              bind:value={themeStore.config.tileGapPx}
              oninput={() => themeStore.persistAndApply()}
            />
          </label>

          <label class="friendly-slider">
            <div class="sl-head">
              <strong>Focused Tile Border</strong>
              <span>{themeStore.config.activeBorderPx}px</span>
            </div>
            <input
              type="range"
              min="1"
              max="3"
              bind:value={themeStore.config.activeBorderPx}
              oninput={() => themeStore.persistAndApply()}
            />
          </label>
        </div>

        <div class="toggle-list">
          <label class="toggle-row">
            <div>
              <strong>Show Virtual Workspaces [1..4] in Top Bar</strong>
              <span>Switch between 4 independent tiling desktops (also available via Alt+1..4).</span>
            </div>
            <input
              type="checkbox"
              bind:checked={themeStore.config.topBar.workspaces}
              onchange={() => themeStore.persistAndApply()}
            />
          </label>

          <label class="toggle-row">
            <div>
              <strong>Show Live Disk &amp; RAM Usage in Top Bar</strong>
              <span>Compact hardware resource meter next to the search bar.</span>
            </div>
            <input
              type="checkbox"
              bind:checked={themeStore.config.topBar.telemetry}
              onchange={() => themeStore.persistAndApply()}
            />
          </label>

          <label class="toggle-row">
            <div>
              <strong>Use Standard OS Window Titlebar</strong>
              <span>Enable the native Windows/macOS/Linux frame instead of ARK's custom frameless bar.</span>
            </div>
            <input
              type="checkbox"
              checked={themeStore.config.nativeWindowFrame}
              onchange={(e) =>
                void themeStore.setNativeWindowFrame((e.currentTarget as HTMLInputElement).checked)}
            />
          </label>
        </div>
      </section>

      <section class="group-card">
        <div class="dotfile-head">
          <div class="group-title">
            <strong>Custom Theme JSON (Share or Import Palette)</strong>
            <span>Export your colors &amp; geometry as a JSON config or paste a community theme.</span>
          </div>
          <div style="display:flex;gap:6px">
            <button type="button" class="ark-btn" onclick={exportDotfile}>
              <ArkIcon name="act-export" size={14} {motionTier} />
              Export JSON
            </button>
            <button type="button" class="ark-btn-primary" onclick={applyDotfile}>
              <ArkIcon name="act-import" size={14} {motionTier} />
              Apply JSON
            </button>
          </div>
        </div>
        <textarea
          bind:value={dotfileText}
          rows="5"
          class="ark-mono"
          placeholder="Click 'Export JSON' to inspect your current theme, or paste custom theme JSON here…"
        ></textarea>
      </section>
    {:else}
      <header class="sec-header">
        <h2>About ARK Knowledge Ecosystem</h2>
        <p>Lightweight, offline-first civilizational knowledge engine written in Rust.</p>
      </header>

      <section class="group-card">
        <div class="group-title">
          <strong>Application &amp; Engine Release</strong>
          <span>All 14 Rust workspace crates and the desktop/mobile shell move in lockstep SemVer.</span>
        </div>

        <div class="about-stats">
          <div class="stat-pill">
            <span>ARK Version</span>
            <strong class="ark-mono">
              v{snapshot?.engine_version ?? "0.1.0"}
              {#if snapshot?.build_channel}
                <span class="rec-tag" style="margin-left:6px;text-transform:uppercase">
                  {snapshot.build_channel}
                </span>
              {/if}
            </strong>
            {#if snapshot?.git_commit}
              <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
                Commit {snapshot.git_commit} · 14 crates lockstep
              </span>
            {/if}
          </div>
          <div class="stat-pill">
            <span>Core Stack</span>
            <strong>Rust · Tauri v2 · Tantivy · SQLite WAL</strong>
            <span style="font-size:11px;color:var(--ark-ink-muted)">Zero unsafe code workspace policy</span>
          </div>
          <div class="stat-pill">
            <span>Portable Folder Schema</span>
            <strong class="ark-mono">
              ark-workspace v{snapshot?.contracts?.workspace_schema_version ?? snapshot?.workspace_schema_version ?? 1}
            </strong>
            <span style="font-size:11px;color:var(--ark-ok)">Forward/backward guard active ✓</span>
          </div>
        </div>
      </section>

      <section class="group-card">
        <div class="dotfile-head">
          <div class="group-title">
            <strong>Major Release Updates (Privacy-First · Manual Only)</strong>
            <span>ARK never connects to the internet in the background. Check GitHub Releases only when you want a major upgrade — your workspace data folder stays untouched.</span>
          </div>
          <button
            type="button"
            class="ark-btn-primary"
            disabled={checkingRelease}
            onclick={checkForMajorUpdates}
          >
            <ArkIcon name="ui-refresh" size={14} {motionTier} />
            {checkingRelease ? "Checking GitHub…" : "Check for Major Updates"}
          </button>
        </div>

        {#if releaseReport}
          <div class="stat-pill">
            <div style="display:flex;justify-content:space-between;align-items:center;gap:8px;flex-wrap:wrap">
              <strong style="color: {releaseReport.update_available ? 'var(--ark-ok)' : 'var(--ark-ink)'}">
                {releaseReport.status_message}
              </strong>
              <button
                type="button"
                class="ark-btn"
                style="font-size:11.5px;padding:3px 9px"
                onclick={() => {
                  void navigator.clipboard.writeText(releaseReport!.release_url);
                  feedback = `Copied release page URL: ${releaseReport!.release_url}`;
                }}
              >
                Copy Release URL
              </button>
            </div>

            {#if releaseReport.update_available}
              {#if releaseReport.release_notes}
                <pre class="ark-mono" style="margin:6px 0 0;white-space:pre-wrap;font-size:11.5px;color:var(--ark-ink-muted);max-height:150px;overflow-y:auto">{releaseReport.release_notes}</pre>
              {/if}
              {#if releaseReport.assets.length > 0}
                <div style="display:flex;gap:6px;flex-wrap:wrap;margin-top:6px">
                  {#each releaseReport.assets as asset}
                    <button
                      type="button"
                      class="ark-btn"
                      style="font-size:11.5px;padding:4px 9px"
                      title="Click to copy direct installer download link"
                      onclick={() => {
                        void navigator.clipboard.writeText(asset.download_url);
                        feedback = `Copied installer link for ${asset.name}`;
                      }}
                    >
                      [{asset.platform.toUpperCase()}] {asset.name} ({fmtDisk(asset.size_bytes)})
                    </button>
                  {/each}
                </div>
              {/if}
            {/if}
          </div>
        {/if}
      </section>

      <section class="group-card">
        <div class="group-title">
          <strong>Independent Data &amp; Format Schema Contracts</strong>
          <span>Format versions only increment on disk/wire layout changes so your external folders and bundles remain compatible across app updates.</span>
        </div>

        <div class="about-stats">
          <div class="stat-pill">
            <span>Vault &amp; Learn Databases</span>
            <strong class="ark-mono">
              Vault DB v{snapshot?.contracts?.vault_sqlite_schema_version ?? 1} · Learn DB v{snapshot?.contracts?.learn_sqlite_schema_version ?? 1}
            </strong>
          </div>
          <div class="stat-pill">
            <span>Porter &amp; Catalog Contracts</span>
            <strong class="ark-mono">
              Bundle v{snapshot?.contracts?.porter_bundle_schema_version ?? 1} · Feed v{snapshot?.contracts?.catalog_feed_schema_version ?? 1} · Pack v{snapshot?.contracts?.overlay_manifest_schema_version ?? 1}
            </strong>
          </div>
          <div class="stat-pill">
            <span>Embedded Micro Format</span>
            <strong class="ark-mono">
              .arkmicro v{snapshot?.contracts?.micro_format_version ?? snapshot?.micro_format_version ?? 1} (#![no_std])
            </strong>
          </div>
        </div>

        <p class="legal-note">
          ARK is an independent open-format knowledge reader and organizer and is not affiliated with Wikimedia Foundation, OpenZIM, Kiwix, OpenStreetMap, or Protomaps. Imported knowledge archives retain their respective publisher licenses (such as CC BY-SA 4.0 or ODbL). All medical, survival, and engineering reference materials accessed through ARK are provided strictly <b>"AS IS"</b> for educational and informational purposes only and do not constitute professional medical or emergency advice.
        </p>
      </section>
    {/if}

    {#if feedback}
      <div class="feedback-banner">{feedback}</div>
    {/if}
  </div>
</div>

<style>
  .settings-shell {
    height: 100%;
    display: flex;
    overflow: hidden;
  }
  @media (max-width: 720px) {
    .settings-shell {
      flex-direction: column;
    }
  }
  .settings-nav {
    width: var(--sidebar-w, 235px);
    min-width: 0;
    flex-shrink: 0;
    background: var(--ark-bg-elev);
    padding: 14px 10px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    overflow-y: auto;
  }
  .nav-heading {
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.06em;
    color: var(--ark-ink-muted);
    padding: 4px 10px 8px;
  }
  .nav-tab {
    width: 100%;
    text-align: left;
    padding: 9px 11px;
    border-radius: var(--ark-radius-sm);
    align-items: flex-start;
    gap: 10px;
    border: 1px solid transparent;
  }
  .nav-tab:hover {
    background: color-mix(in srgb, var(--ark-ink) 5%, transparent);
  }
  .nav-tab.active {
    background: var(--ark-bg-card);
    border-color: var(--ark-line-strong);
  }
  .nav-txt {
    display: grid;
    gap: 1px;
  }
  .nav-txt strong {
    font-size: 13px;
  }
  .nav-txt span {
    font-size: 11px;
    color: var(--ark-ink-muted);
    line-height: 1.3;
  }
  .nav-footer {
    margin-top: auto;
    padding-top: 12px;
  }
  .settings-content {
    flex: 1;
    min-width: 0;
    overflow-y: auto;
    padding: 20px 26px 36px;
    display: grid;
    gap: 16px;
    align-content: start;
  }
  .sec-header h2 {
    margin: 0;
    font-size: 19px;
    letter-spacing: -0.015em;
  }
  .sec-header p {
    margin: 4px 0 0;
    font-size: 13px;
    color: var(--ark-ink-muted);
  }
  .group-card {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 16px 18px;
    display: grid;
    gap: 14px;
  }
  .group-title {
    display: grid;
    gap: 2px;
  }
  .group-title strong {
    font-size: 14px;
  }
  .group-title span {
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .choice-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(230px, 1fr));
    gap: 10px;
  }
  .choice-grid.three {
    grid-template-columns: repeat(auto-fit, minmax(195px, 1fr));
  }
  .choice-card {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    text-align: left;
    padding: 13px 14px;
    background: var(--ark-bg-card);
    border: 1.5px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    gap: 6px;
  }
  .choice-card.selected,
  .theme-tile.selected,
  .opt-pill.selected {
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 10%, var(--ark-bg-card));
  }
  .choice-card p {
    margin: 0;
    font-size: 12px;
    color: var(--ark-ink-muted);
    line-height: 1.45;
  }
  .choice-head {
    width: 100%;
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .rec-tag,
  .pro-tag {
    font-size: 10.5px;
    padding: 2px 7px;
    border-radius: 99px;
    border: 1px solid var(--ark-line-strong);
  }
  .themes-gallery {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(150px, 1fr));
    gap: 10px;
  }
  .theme-tile {
    display: grid;
    gap: 8px;
    padding: 10px;
    background: var(--ark-bg-card);
    border: 1.5px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    text-align: left;
  }
  .mini-window {
    width: 100%;
    height: 58px;
    border-radius: 6px;
    border: 1px solid;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }
  .mini-top {
    height: 14px;
    border-bottom: 1px solid;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 6px;
  }
  .mini-top span {
    width: 6px;
    height: 6px;
    border-radius: 50%;
  }
  .mini-card {
    margin: 6px;
    flex: 1;
    border-radius: 4px;
    border: 1px solid;
    padding: 5px 7px;
    display: grid;
    gap: 4px;
    align-content: center;
  }
  .mini-line {
    height: 3.5px;
    border-radius: 99px;
    width: 78%;
    opacity: 0.85;
  }
  .mini-line.short {
    width: 48%;
    opacity: 0.55;
  }
  .theme-meta {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    font-size: 12px;
  }
  .theme-meta span {
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .pill-choices {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .opt-pill {
    padding: 7px 14px;
    background: var(--ark-bg-card);
    border: 1.5px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12.5px;
    font-weight: 550;
  }
  .two-sliders,
  .three-sliders {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(210px, 1fr));
    gap: 14px;
  }
  .friendly-slider {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 11px 13px;
    display: grid;
    gap: 7px;
  }
  .sl-head {
    display: flex;
    justify-content: space-between;
    font-size: 12.5px;
  }
  .sl-head span {
    color: var(--ark-ink-muted);
  }
  .sl-marks {
    display: flex;
    justify-content: space-between;
    font-size: 10.5px;
    color: var(--ark-ink-muted);
  }
  .live-book-preview {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 18px 22px;
    font-family: var(--ark-reader-font);
    font-size: var(--ark-reader-size);
    line-height: 1.66;
  }
  .live-book-preview h3 {
    margin: 0 0 8px;
    max-width: var(--ark-reader-measure);
    font-size: 1.25em;
  }
  .live-book-preview p {
    margin: 0;
    max-width: var(--ark-reader-measure);
  }
  .toggle-list {
    display: grid;
    gap: 8px;
  }
  .toggle-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 16px;
    padding: 11px 14px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    cursor: pointer;
  }
  .toggle-row div {
    display: grid;
    gap: 2px;
  }
  .toggle-row strong {
    font-size: 13px;
  }
  .toggle-row span {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .toggle-row input[type="checkbox"] {
    width: 18px;
    height: 18px;
    flex-shrink: 0;
  }
  .dotfile-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 10px;
  }
  .about-stats {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 10px;
  }
  .stat-pill {
    padding: 11px 13px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    display: grid;
    gap: 3px;
  }
  .stat-pill span {
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .legal-note {
    margin: 0;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
    line-height: 1.6;
  }
  .feedback-banner {
    padding: 9px 13px;
    background: color-mix(in srgb, var(--ark-ok) 15%, var(--ark-bg-elev));
    border: 1px solid var(--ark-ok);
    border-radius: var(--ark-radius-sm);
    font-size: 12.5px;
  }
</style>
