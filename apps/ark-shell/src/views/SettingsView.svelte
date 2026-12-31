<script lang="ts">
  import { onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { pickDirectory } from "../lib/dialogs";
  import {
    BUILTIN_THEMES,
    DEFAULT_SHORTCUTS,
    SHORTCUT_DESCRIPTIONS,
    formatShortcutFromEvent,
    themeStore,
  } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    DockPosition,
    EngineSnapshot,
    LayoutFormMode,
    MotionTier,
    ReaderFontFamily,
    ReleaseUpdateCheckReport,
    ResourceMode,
    ShortcutActionId,
    StorageCleanupResult,
    WorkspaceDiskBreakdown,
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
    | "appearance"
    | "shortcuts"
    | "storage"
    | "reading"
    | "performance"
    | "advanced"
    | "about";
  let section = $state<SettingsSection>("appearance");
  let settingsQuery = $state("");

  interface SettingsSearchItem {
    section: SettingsSection;
    title: string;
    desc: string;
    keywords: string;
  }

  const SETTINGS_SEARCH_INDEX: SettingsSearchItem[] = [
    {
      section: "appearance",
      title: "Responsive Mobile / Desktop Layout",
      desc: "Auto-switch below 760px, Desktop Tiling, or Mobile Compact",
      keywords: "mobile phone compact tablet auto responsive layout мобильный телефон компакт адаптивный",
    },
    {
      section: "appearance",
      title: "Interface Personality & Style",
      desc: "Simple & Calm vs. Pro Tiling (Linux Style)",
      keywords: "profile personality style linux everyday operator профиль стиль интерфейс линукс",
    },
    {
      section: "appearance",
      title: "Color Theme Palette",
      desc: "Parchment, Graphite, OLED, Nord, Gruvbox, Catppuccin",
      keywords: "theme color dark light palette oled nord gruvbox тема цвет темная светлая",
    },
    {
      section: "appearance",
      title: "Navigation Dock Position",
      desc: "Left sidebar, bottom dock, top bar, or hidden",
      keywords: "dock sidebar navigation position left top bottom док меню панель слева снизу",
    },
    {
      section: "shortcuts",
      title: "System Tray & Close-to-Tray",
      desc: "Minimize on close, start minimized, hide or quit ARK",
      keywords: "tray minimize close background start icon трей сворачивать закрытие фон иконка",
    },
    {
      section: "shortcuts",
      title: "Context Menu (Right-Click / Long-Press)",
      desc: "Custom ARK menu on mouse right-click and mobile long-press",
      keywords: "context menu right click long press touch контекстное меню правый клик долгое нажатие",
    },
    {
      section: "shortcuts",
      title: "Global Keyboard Shortcuts",
      desc: "Record custom hotkeys for search, capture, splits, Zen mode",
      keywords: "hotkey shortcut keybind keyboard ctrl alt хоткеи горячие клавиши бинд",
    },
    {
      section: "shortcuts",
      title: "Default Search Scope & Trash Confirmation",
      desc: "All sources vs. selected only, confirm before moving notes to trash",
      keywords: "search scope trash delete confirm поиск область корзина удаление подтверждение",
    },
    {
      section: "storage",
      title: "Portable Workspace Folder",
      desc: "Choose external folder for all notes, archives, indexes & settings",
      keywords: "storage folder directory portable usb drive path папка хранилище диск переносимый путь",
    },
    {
      section: "storage",
      title: "Storage Breakdown & Maintenance",
      desc: "Clean leftover download staging files and rebuild compact search indexes",
      keywords: "staging cleanup indexes disk size cache rebuild compact кэш очистка индексы место вес пересборка",
    },
    {
      section: "reading",
      title: "Reader Font, Text Size & Column Width",
      desc: "Sans / Serif / Mono font family, size slider, page measure",
      keywords: "font serif sans mono text size width reading comfort шрифт размер текста ширина чтение",
    },
    {
      section: "performance",
      title: "Power & Animation Mode",
      desc: "Battery Saver (Eco), Balanced, or Maximum Speed",
      keywords: "power eco balanced performance battery ram animations lottie батарея режим скорость экономия анимации",
    },
    {
      section: "performance",
      title: "Startup & Session Restore",
      desc: "Reopen last tabs on boot and toggle splash emblem",
      keywords: "startup boot restore tabs session splash заставка старт запуск вкладки восстановление",
    },
    {
      section: "advanced",
      title: "Tiling Geometry & Window Frame",
      desc: "Corner rounding, tile gaps, borders, Waybar indicators, native titlebar",
      keywords: "tiling radius gap border waybar telemetry workspaces native titlebar тайлинг отступ рамка заголовок",
    },
    {
      section: "advanced",
      title: "Custom Theme JSON (Dotfile)",
      desc: "Export or import palette & geometry JSON configuration",
      keywords: "json dotfile export import custom theme конфиг экспорт импорт тема",
    },
    {
      section: "about",
      title: "Version, Updates & Schema Contracts",
      desc: "Check for major GitHub releases, SemVer, legal disclaimer",
      keywords: "version update github release schema legal license версия обновление релиз лицензия",
    },
  ];

  const settingsMatches = $derived.by(() => {
    const q = settingsQuery.trim().toLowerCase();
    if (!q) return [];
    return SETTINGS_SEARCH_INDEX.filter(
      (item) =>
        item.title.toLowerCase().includes(q) ||
        item.desc.toLowerCase().includes(q) ||
        item.keywords.toLowerCase().includes(q),
    ).slice(0, 6);
  });

  let storageInfo = $state<WorkspaceStorageInfo | null>(null);
  let diskBreakdown = $state<WorkspaceDiskBreakdown | null>(null);
  let cleaningStaging = $state(false);
  let rebuildingIndexes = $state(false);
  let targetFolderInput = $state("");
  let migrateExisting = $state(true);
  let switchingFolder = $state(false);
  let sidebarWidth = $state(
    Math.min(
      360,
      Math.max(
        195,
        Number(
          typeof localStorage !== "undefined" ? localStorage.getItem("ark.sidebar.settings") : 0,
        ) || 240,
      ),
    ),
  );

  let dotfileText = $state("");
  let feedback = $state<string | null>(null);
  let checkingRelease = $state(false);
  let releaseReport = $state<ReleaseUpdateCheckReport | null>(null);
  let recordingAction = $state<ShortcutActionId | null>(null);

  function handleRecordKeyDown(e: KeyboardEvent) {
    if (!recordingAction) return;
    e.preventDefault();
    e.stopPropagation();
    if (e.key === "Escape") {
      recordingAction = null;
      return;
    }
    const combo = formatShortcutFromEvent(e);
    if (!combo) return;

    const targetId = recordingAction;
    const conflict = SHORTCUT_DESCRIPTIONS.find(
      (s) =>
        s.id !== targetId &&
        themeStore.config.shortcuts[s.id].toLowerCase() === combo.toLowerCase(),
    );
    themeStore.setShortcut(targetId, combo);
    recordingAction = null;
    if (conflict) {
      feedback = `Bound "${combo}" (note: also used by "${conflict.label}").`;
    } else {
      feedback = `Updated shortcut to "${combo}".`;
    }
  }

  $effect(() => {
    if (!recordingAction) return;
    window.addEventListener("keydown", handleRecordKeyDown, true);
    return () => window.removeEventListener("keydown", handleRecordKeyDown, true);
  });

  onDestroy(() => {
    window.removeEventListener("keydown", handleRecordKeyDown, true);
  });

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

  const SECTIONS: {
    id: SettingsSection;
    label: string;
    shortLabel: string;
    desc: string;
    icon: string;
  }[] = [
    {
      id: "appearance",
      label: "Appearance & Mobile",
      shortLabel: "Appearance",
      desc: "Themes, mobile adaptive UX & dock",
      icon: "ui-theme-light",
    },
    {
      id: "shortcuts",
      label: "Shortcuts, Input & Tray",
      shortLabel: "Shortcuts & Tray",
      desc: "Hotkeys, right-click menu & system tray",
      icon: "dev-desktop",
    },
    {
      id: "storage",
      label: "Storage & Folder",
      shortLabel: "Storage",
      desc: "Keep ALL data in any custom folder",
      icon: "res-disk",
    },
    {
      id: "reading",
      label: "Reading Comfort",
      shortLabel: "Reading",
      desc: "Book font, text size & page width",
      icon: "src-book",
    },
    {
      id: "performance",
      label: "Speed & Battery",
      shortLabel: "Speed",
      desc: "Power saving, animations & startup",
      icon: "mode-balanced",
    },
    {
      id: "advanced",
      label: "Advanced & Tiling",
      shortLabel: "Advanced",
      desc: "Window borders, Waybar & JSON themes",
      icon: "ui-sidebar",
    },
    {
      id: "about",
      label: "About ARK",
      shortLabel: "About",
      desc: "Version, updates & legal notice",
      icon: "nav-library",
    },
  ];

  function fmtDisk(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(1)} GiB`;
    return `${Math.round(b / 1024 ** 2)} MiB`;
  }

  async function loadStorageInfo() {
    try {
      const [info, breakdown] = await Promise.all([
        invoke<WorkspaceStorageInfo>("get_workspace_storage_info"),
        invoke<WorkspaceDiskBreakdown>("get_workspace_disk_breakdown"),
      ]);
      storageInfo = info;
      diskBreakdown = breakdown;
      if (!targetFolderInput) {
        targetFolderInput = info.current_data_dir;
      }
    } catch {}
  }

  async function clearStagingCache() {
    cleaningStaging = true;
    try {
      const res = await invoke<StorageCleanupResult>("clear_staging_cache_cmd");
      feedback = `Cleaned staging folder: freed ${fmtDisk(res.freed_bytes)} (${res.removed_count} file(s)).`;
      await loadStorageInfo();
      if (onRefreshEngine) await onRefreshEngine();
    } catch (err) {
      feedback = `Could not clean staging: ${String(err)}`;
    } finally {
      cleaningStaging = false;
    }
  }

  async function rebuildCompactIndexes() {
    rebuildingIndexes = true;
    try {
      const res = await invoke<StorageCleanupResult>("rebuild_compact_indexes_cmd");
      feedback = `Cleared ${res.removed_count} index(es) (${fmtDisk(res.freed_bytes)}). Compact v2 indexes will rebuild smoothly in the background.`;
      await loadStorageInfo();
      if (onRefreshEngine) await onRefreshEngine();
    } catch (err) {
      feedback = `Could not rebuild indexes: ${String(err)}`;
    } finally {
      rebuildingIndexes = false;
    }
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

<div class={["settings-shell", themeStore.isMobile && "is-mobile"]} style="--sidebar-w: {sidebarWidth}px;">
  <aside class={["settings-nav", themeStore.isMobile && "mobile-strip"]}>
    {#if !themeStore.isMobile}
      <div class="nav-heading">Settings</div>
    {/if}

    <div class="settings-search-wrap">
      <ArkIcon name="act-search" size={13} motionTier="off" />
      <input
        bind:value={settingsQuery}
        placeholder={themeStore.isMobile ? "Find setting…" : "Find setting (tray, font, трей)…"}
      />
      {#if settingsQuery}
        <button
          type="button"
          class="ss-clear"
          aria-label="Clear settings search"
          onclick={() => (settingsQuery = "")}
        >
          ✕
        </button>
      {/if}
    </div>

    {#each SECTIONS as item}
      <button
        type="button"
        class={["nav-tab", section === item.id && "active"]}
        onclick={() => (section = item.id)}
      >
        <ArkIcon name={item.icon} size={themeStore.isMobile ? 15 : 17} {motionTier} />
        {#if themeStore.isMobile}
          <span class="m-sec-lbl">{item.shortLabel}</span>
        {:else}
          <div class="nav-txt">
            <strong>{item.label}</strong>
            <span>{item.desc}</span>
          </div>
        {/if}
      </button>
    {/each}

    {#if !themeStore.isMobile}
      <div class="nav-footer">
        <button
          type="button"
          class="ark-btn"
          style="width:100%;justify-content:center;font-size:12px"
          onclick={() => {
            themeStore.resetDefaults();
            feedback = "Restored default appearance, shortcuts, and reading settings.";
          }}
        >
          Reset All to Default
        </button>
      </div>
    {/if}
  </aside>

  {#if !themeStore.isMobile}
    <SidebarResizer
      width={sidebarWidth}
      minWidth={195}
      maxWidth={360}
      defaultWidth={240}
      storageKey="ark.sidebar.settings"
      label="Resize settings navigation"
      onResize={(w) => (sidebarWidth = w)}
    />
  {/if}

  <div class="settings-content">
    {#if settingsQuery.trim()}
      <section class="group-card settings-matches-card">
        <div class="group-title">
          <strong>Search Results for “{settingsQuery.trim()}” ({settingsMatches.length})</strong>
          <span>Click any match to jump straight to that section.</span>
        </div>
        {#if settingsMatches.length > 0}
          <div class="ss-results">
            {#each settingsMatches as hit (`${hit.section}|${hit.title}`)}
              <button
                type="button"
                class="ss-result-row"
                onclick={() => {
                  section = hit.section;
                  settingsQuery = "";
                }}
              >
                <div class="ss-r-txt">
                  <strong>{hit.title}</strong>
                  <span>{hit.desc}</span>
                </div>
                <span class="rec-tag" style="text-transform:capitalize">{hit.section}</span>
              </button>
            {/each}
          </div>
        {:else}
          <span style="font-size:12px;color:var(--ark-ink-muted)">
            No matching settings found. Try "theme", "tray", "font", "hotkeys", or "папка".
          </span>
        {/if}
      </section>
    {/if}

    {#if section === "appearance"}
      <header class="sec-header">
        <h2>Appearance &amp; Form Factor</h2>
        <p>Customize themes, desktop vs. mobile responsive layout, and navigation bar placement.</p>
      </header>

      <section class="group-card">
        <div class="group-title">
          <strong>1. Responsive Device &amp; Mobile Layout</strong>
          <span>ARK automatically adapts into a thumb-friendly mobile app when narrowed below 760px, or you can lock either mode.</span>
        </div>

        <div class="choice-grid three">
          {#each [
            {
              id: "auto",
              title: "Auto (Responsive)",
              desc: "Switches smoothly between Desktop Tiling and Mobile Compact UX based on screen width.",
              icon: "dev-mobile",
              badge: "Default",
            },
            {
              id: "desktop",
              title: "Desktop Tiling",
              desc: "Always keep multi-pane split tiling, sidebars, and desktop top bar.",
              icon: "dev-desktop",
              badge: "",
            },
            {
              id: "mobile",
              title: "Mobile Compact",
              desc: "Thumb-friendly bottom bar, single full-screen pane, and slide-over drawers at any window size.",
              icon: "dev-mobile",
              badge: "Phone UX",
            },
          ] as fm}
            <button
              type="button"
              class={["choice-card", themeStore.config.layoutMode === fm.id && "selected"]}
              onclick={() => themeStore.setLayoutMode(fm.id as LayoutFormMode)}
            >
              <div class="choice-head">
                <ArkIcon name={fm.icon} size={20} {motionTier} />
                {#if fm.badge}
                  <span class="rec-tag">{fm.badge}</span>
                {/if}
              </div>
              <strong>{fm.title}</strong>
              <p>{fm.desc}</p>
            </button>
          {/each}
        </div>
      </section>

      <section class="group-card">
        <div class="group-title">
          <strong>2. Interface Personality</strong>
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
          <strong>3. Color Theme</strong>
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

      {#if !themeStore.isMobile}
        <section class="group-card">
          <div class="group-title">
            <strong>4. Desktop Navigation Dock Position</strong>
            <span>Place your primary module icons where they feel most natural (mobile mode automatically uses a bottom tab bar).</span>
          </div>

          <div class="pill-choices">
            {#each [
              { id: "left", label: "Left Sidebar" },
              { id: "bottom", label: "Bottom Dock" },
              { id: "top", label: "Top Bar" },
              { id: "hidden", label: "Hidden (Shortcut Only)" },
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
      {/if}
    {:else if section === "shortcuts"}
      <header class="sec-header">
        <h2>Shortcuts, Context Menu &amp; System Tray</h2>
        <p>Customize global hotkeys, right-click &amp; mobile long-press menus, and background tray behavior.</p>
      </header>

      <section class="group-card">
        <div class="dotfile-head">
          <div class="group-title">
            <strong>System Tray &amp; Window Close Behavior</strong>
            <span>Keep ARK ready in the OS tray for instant zero-latency knowledge lookup without reloading indexes.</span>
          </div>
          <div style="display:flex;gap:6px;flex-wrap:wrap">
            <button
              type="button"
              class="ark-btn"
              onclick={() => void invoke("hide_to_system_tray").catch(() => {})}
            >
              <ArkIcon name="ui-minus" size={13} {motionTier} />
              Hide to Tray Now
            </button>
            <button
              type="button"
              class="ark-btn"
              style="color:var(--ark-danger)"
              onclick={() => void invoke("quit_ark_app").catch(() => {})}
            >
              <ArkIcon name="ui-close" size={13} motionTier="off" />
              Quit ARK Completely
            </button>
          </div>
        </div>

        <div class="toggle-list">
          <label class="toggle-row">
            <div>
              <strong>Minimize to System Tray when closing window (✕)</strong>
              <span>Clicking Close hides ARK cleanly into the system tray icon instead of terminating the engine.</span>
            </div>
            <input
              type="checkbox"
              bind:checked={themeStore.config.closeToTray}
              onchange={() => themeStore.persistAndApply()}
            />
          </label>

          <label class="toggle-row">
            <div>
              <strong>Start quietly minimized in System Tray on launch</strong>
              <span>Boot ARK in the background so you can summon it anytime from the tray icon.</span>
            </div>
            <input
              type="checkbox"
              bind:checked={themeStore.config.startMinimizedToTray}
              onchange={() => themeStore.persistAndApply()}
            />
          </label>
        </div>
      </section>

      <section class="group-card">
        <div class="group-title">
          <strong>Context Menu, Search &amp; Safety Preferences</strong>
        </div>

        <div class="toggle-list">
          <label class="toggle-row">
            <div>
              <strong>Use ARK Custom Context Menu (Right-Click &amp; Mobile Long-Press)</strong>
              <span>Tailored actions for text fields, article quotes, tabs, notes, and offline speech (Shift + Right-Click in dev builds opens native Inspect).</span>
            </div>
            <input
              type="checkbox"
              bind:checked={themeStore.config.customContextMenu}
              onchange={() => themeStore.persistAndApply()}
            />
          </label>

          <label class="toggle-row">
            <div>
              <strong>Ask confirmation before moving Vault notes to Trash</strong>
              <span>Extra safety prompt before deleting a note (trashed notes remain recoverable in the Recycle Bin).</span>
            </div>
            <input
              type="checkbox"
              bind:checked={themeStore.config.confirmBeforeTrash}
              onchange={() => themeStore.persistAndApply()}
            />
          </label>
        </div>

        <div style="display:flex;justify-content:space-between;align-items:center;gap:10px;flex-wrap:wrap">
          <div class="group-title">
            <strong>Default Library Search Scope</strong>
            <span>Choose whether opening Library searches across all mounted archives or only the highlighted source.</span>
          </div>
          <div class="pill-choices">
            {#each [
              { id: "all", label: "All Sources" },
              { id: "selected", label: "Selected Source Only" },
            ] as scOpt}
              <button
                type="button"
                class={["opt-pill", themeStore.config.defaultSearchScope === scOpt.id && "selected"]}
                onclick={() => {
                  themeStore.config.defaultSearchScope = scOpt.id as "all" | "selected";
                  themeStore.persistAndApply();
                }}
              >
                {scOpt.label}
              </button>
            {/each}
          </div>
        </div>
      </section>

      <section class="group-card">
        <div class="dotfile-head">
          <div class="group-title">
            <strong>Global Keyboard Shortcuts</strong>
            <span>Click any shortcut badge to record a new key combination (press Esc to cancel).</span>
          </div>
          <button
            type="button"
            class="ark-btn"
            onclick={() => {
              themeStore.resetShortcuts();
              feedback = "Restored default keyboard shortcuts.";
            }}
          >
            <ArkIcon name="ui-refresh" size={13} {motionTier} />
            Reset Shortcuts
          </button>
        </div>

        <div class="shortcuts-list">
          {#each SHORTCUT_DESCRIPTIONS as scItem}
            <div class={["shortcut-row", recordingAction === scItem.id && "recording"]}>
              <div class="sc-info">
                <strong>{scItem.label}</strong>
                <span>{scItem.desc}</span>
              </div>
              <div class="sc-actions">
                <button
                  type="button"
                  class={["sc-badge ark-mono", recordingAction === scItem.id && "active"]}
                  onclick={() =>
                    (recordingAction = recordingAction === scItem.id ? null : scItem.id)}
                >
                  {#if recordingAction === scItem.id}
                    Press keys… (Esc)
                  {:else}
                    {themeStore.config.shortcuts[scItem.id]}
                  {/if}
                </button>
                {#if themeStore.config.shortcuts[scItem.id] !== DEFAULT_SHORTCUTS[scItem.id]}
                  <button
                    type="button"
                    class="ark-btn"
                    style="padding:4px 7px;font-size:11px"
                    title="Reset to {DEFAULT_SHORTCUTS[scItem.id]}"
                    onclick={() =>
                      themeStore.setShortcut(scItem.id, DEFAULT_SHORTCUTS[scItem.id])}
                  >
                    Reset
                  </button>
                {/if}
              </div>
            </div>
          {/each}
        </div>
      </section>
    {:else if section === "storage"}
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
              style="flex:1;min-width:200px"
            />
            <button type="button" class="ark-btn" onclick={browseWorkspaceFolder}>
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
          Inside this folder ARK stores: <code>vault/</code> (notes &amp; nested folders), <code>packages/</code> (downloaded wikis &amp; maps), <code>indexes/</code> (search &amp; graph), <code>catalogs/</code> (mirror registry), and <code>config/</code> (themes, hotkeys &amp; tab layout).
        </div>
      </section>

      <section class="group-card">
        <div class="group-title">
          <strong>Storage Breakdown &amp; Maintenance</strong>
          <span>Inspect disk usage inside your workspace, purge leftover download chunks, or rebuild compact v2 search indexes without losing full-text search.</span>
        </div>

        {#if diskBreakdown}
          <div class="about-stats">
            <div class="stat-pill">
              <span>Packages (.zim / .pmtiles)</span>
              <strong class="ark-mono">{fmtDisk(diskBreakdown.packages_bytes)}</strong>
            </div>
            <div class="stat-pill">
              <span>Search Indexes (Compact v2)</span>
              <strong class="ark-mono">{fmtDisk(diskBreakdown.indexes_bytes)}</strong>
            </div>
            <div class="stat-pill">
              <span>Download Staging (.part)</span>
              <strong
                class="ark-mono"
                style="color: {diskBreakdown.staging_bytes > 0 ? 'var(--ark-warn)' : 'var(--ark-ink)'}"
              >
                {fmtDisk(diskBreakdown.staging_bytes)}
                {#if diskBreakdown.staging_file_count > 0}
                  <span style="font-size:11px;font-weight:400;color:var(--ark-ink-muted)">
                    ({diskBreakdown.staging_file_count} files)
                  </span>
                {/if}
              </strong>
            </div>
            <div class="stat-pill">
              <span>Personal Vault &amp; Catalogs</span>
              <strong class="ark-mono">
                {fmtDisk(diskBreakdown.vault_bytes + diskBreakdown.catalogs_bytes)}
              </strong>
            </div>
          </div>

          {#if diskBreakdown.in_cloud_sync_folder}
            <div class="stat-pill" style="border-color:var(--ark-warn)">
              <strong style="color:var(--ark-warn);font-size:12.5px">
                Cloud-sync folder detected (e.g. OneDrive / Dropbox)
              </strong>
              <span style="font-size:11.5px;color:var(--ark-ink-muted)">
                Moving your ARK workspace outside cloud-synced folders (such as <code>C:\ARK-DATA</code>) avoids constant disk thrashing and saves cloud quota.
              </span>
            </div>
          {/if}

          <div style="display:flex;gap:8px;flex-wrap:wrap">
            <button
              type="button"
              class="ark-btn"
              disabled={cleaningStaging || diskBreakdown.staging_bytes === 0}
              onclick={() => void clearStagingCache()}
            >
              <ArkIcon name="ui-trash" size={14} {motionTier} />
              {cleaningStaging
                ? "Cleaning Staging…"
                : `Clean Staging (${fmtDisk(diskBreakdown.staging_bytes)})`}
            </button>
            <button
              type="button"
              class="ark-btn"
              disabled={rebuildingIndexes}
              onclick={() => void rebuildCompactIndexes()}
            >
              <ArkIcon name="ui-refresh" size={14} {motionTier} />
              {rebuildingIndexes ? "Clearing Indexes…" : "Rebuild Compact Indexes"}
            </button>
          </div>
        {:else}
          <div style="font-size:12px;color:var(--ark-ink-muted)">Calculating workspace disk usage…</div>
        {/if}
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

        <div class="toggle-list">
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

          <label class="toggle-row">
            <div>
              <strong>Show animated ARK splash emblem on launch</strong>
              <span>Disable for instant 0ms window reveal on startup.</span>
            </div>
            <input
              type="checkbox"
              bind:checked={themeStore.config.showSplashOnBoot}
              onchange={() => themeStore.persistAndApply()}
            />
          </label>
        </div>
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
              <strong>Show Split &amp; Zen Controls in Top Bar</strong>
              <span>Quick buttons for splitting tiles and entering distraction-free Zen focus.</span>
            </div>
            <input
              type="checkbox"
              bind:checked={themeStore.config.topBar.splitControls}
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
              v{snapshot?.engine_version ?? "0.3.2"}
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

        {#if themeStore.isMobile}
          <button
            type="button"
            class="ark-btn"
            style="justify-content:center;width:100%"
            onclick={() => {
              themeStore.resetDefaults();
              feedback = "Restored default appearance, shortcuts, and reading settings.";
            }}
          >
            Reset All Settings to Default
          </button>
        {/if}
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
  .settings-shell.is-mobile {
    flex-direction: column;
  }
  .settings-nav {
    width: var(--sidebar-w, 240px);
    min-width: 0;
    flex-shrink: 0;
    background: var(--ark-bg-elev);
    padding: 14px 10px;
    display: flex;
    flex-direction: column;
    gap: 5px;
    overflow-y: auto;
  }
  .settings-nav.mobile-strip {
    width: 100%;
    flex-direction: row;
    align-items: center;
    padding: 8px 10px;
    gap: 6px;
    overflow-x: auto;
    overflow-y: hidden;
    border-bottom: 1px solid var(--ark-line);
  }
  .settings-nav.mobile-strip::-webkit-scrollbar {
    height: 0;
  }
  .settings-nav.mobile-strip .nav-tab {
    width: auto;
    flex-shrink: 0;
    align-items: center;
    padding: 7px 11px;
    gap: 6px;
  }
  .m-sec-lbl {
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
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
  .settings-shell.is-mobile .settings-content {
    padding: 14px 14px 28px;
    gap: 12px;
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
  .settings-shell.is-mobile .group-card {
    padding: 13px 14px;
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
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 10px;
  }
  .choice-grid.three {
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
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
    grid-template-columns: repeat(auto-fill, minmax(142px, 1fr));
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
  .toggle-list,
  .shortcuts-list {
    display: grid;
    gap: 8px;
  }
  .toggle-row,
  .shortcut-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 14px;
    padding: 11px 14px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .toggle-row {
    cursor: pointer;
  }
  .shortcut-row.recording {
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 9%, var(--ark-bg-card));
  }
  .toggle-row div,
  .sc-info {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .toggle-row strong,
  .sc-info strong {
    font-size: 13px;
  }
  .toggle-row span,
  .sc-info span {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .toggle-row input[type="checkbox"] {
    width: 18px;
    height: 18px;
    flex-shrink: 0;
  }
  .sc-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }
  .sc-badge {
    padding: 5px 11px;
    font-size: 12px;
    font-weight: 650;
    border: 1px solid var(--ark-line-strong);
    background: var(--ark-bg-elev);
    border-radius: var(--ark-radius-sm);
  }
  .sc-badge.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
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
    grid-template-columns: repeat(auto-fit, minmax(170px, 1fr));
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
  .settings-search-wrap {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    margin: 0 2px 4px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    flex-shrink: 0;
  }
  .settings-search-wrap input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    padding: 6px 0;
    font-size: 12px;
  }
  .settings-nav.mobile-strip .settings-search-wrap {
    min-width: 145px;
    margin: 0;
  }
  .ss-clear {
    padding: 2px 4px;
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .settings-matches-card {
    border-color: var(--ark-accent);
  }
  .ss-results {
    display: grid;
    gap: 6px;
  }
  .ss-result-row {
    width: 100%;
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    text-align: left;
    padding: 9px 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .ss-result-row:hover {
    border-color: var(--ark-accent);
  }
  .ss-r-txt {
    display: grid;
    gap: 1px;
    min-width: 0;
  }
  .ss-r-txt strong {
    font-size: 13px;
  }
  .ss-r-txt span {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  @media (max-width: 720px) {
    .settings-shell:not(.is-mobile) {
      flex-direction: column;
    }
    .shortcut-row {
      flex-wrap: wrap;
    }
  }
</style>
