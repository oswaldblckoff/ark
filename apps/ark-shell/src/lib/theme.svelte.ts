import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import type {
  DockPosition,
  LayoutFormMode,
  ReaderFontFamily,
  ShortcutActionId,
  ShortcutBindings,
  ThemePalette,
  UiCustomization,
  UiProfile,
} from "./types";

const STORAGE_KEY = "ark.ui.customization.v1";
export const MOBILE_BREAKPOINT_PX = 760;

export const DEFAULT_SHORTCUTS: ShortcutBindings = {
  omnibar: "Ctrl+K",
  quickCapture: "Alt+Q",
  newNote: "Ctrl+N",
  settings: "Ctrl+,",
  toggleTheme: "Alt+T",
  zenMode: "F11",
  splitRight: "Alt+\\",
  splitDown: "Alt+-",
  zoomTile: "Alt+F",
  closeTab: "Alt+W",
};

export const SHORTCUT_DESCRIPTIONS: {
  id: ShortcutActionId;
  label: string;
  desc: string;
}[] = [
  {
    id: "omnibar",
    label: "Search & Command Palette",
    desc: "Open global document search, calculator & :commands",
  },
  {
    id: "quickCapture",
    label: "Quick Capture Thought",
    desc: "Instant popup to append to today's Daily Note or Inbox",
  },
  {
    id: "newNote",
    label: "Open Vault / Write Note",
    desc: "Jump directly to Personal Vault to write or clip a note",
  },
  {
    id: "settings",
    label: "Open Settings",
    desc: "Open ARK Settings & Customization",
  },
  {
    id: "toggleTheme",
    label: "Switch Light / Dark Theme",
    desc: "Toggle between warm paper and low-glare dark mode",
  },
  {
    id: "zenMode",
    label: "Zen Focus Mode",
    desc: "Hide navigation bars and tab strips for distraction-free focus",
  },
  {
    id: "splitRight",
    label: "Split Tile Right",
    desc: "Divide active pane into side-by-side columns (desktop mode)",
  },
  {
    id: "splitDown",
    label: "Split Tile Down",
    desc: "Divide active pane into top & bottom rows (desktop mode)",
  },
  {
    id: "zoomTile",
    label: "Maximize / Restore Active Tile",
    desc: "Temporarily expand focused split tile to fill workspace",
  },
  {
    id: "closeTab",
    label: "Close Active Tab",
    desc: "Close currently focused tab in active pane",
  },
];

const MODIFIER_ONLY_KEYS = new Set(["Control", "Shift", "Alt", "Meta", "OS"]);

/** Normalizes a KeyboardEvent into a canonical shortcut string (e.g. `Ctrl+K`, `Alt+\`, `F11`). */
export function formatShortcutFromEvent(e: KeyboardEvent): string | null {
  if (MODIFIER_ONLY_KEYS.has(e.key)) return null;
  const parts: string[] = [];
  if (e.ctrlKey || e.metaKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey) parts.push("Shift");

  let base = e.key;
  if (base === " ") base = "Space";
  else if (base.length === 1) base = base.toUpperCase();

  parts.push(base);
  return parts.join("+");
}

/** Checks whether a KeyboardEvent matches a configured canonical shortcut string. */
export function matchesShortcut(e: KeyboardEvent, binding: string | undefined): boolean {
  if (!binding) return false;
  const pressed = formatShortcutFromEvent(e);
  if (!pressed) return false;
  return pressed.toLowerCase() === binding.trim().toLowerCase();
}

export const BUILTIN_THEMES: ThemePalette[] = [
  {
    id: "parchment",
    name: "ARK Parchment",
    isDark: false,
    bg: "#EFEBD8",
    bgElev: "#F6F3E4",
    bgCard: "#FAF8F0",
    ink: "#2A2428",
    inkMuted: "#6E6568",
    line: "#D9D2B9",
    lineStrong: "#BDB496",
    accent: "#2A2428",
    accentFg: "#EFEBD8",
    ok: "#266B36",
    warn: "#9A5613",
    danger: "#A82E2E",
  },
  {
    id: "graphite",
    name: "ARK Graphite",
    isDark: true,
    bg: "#1B181A",
    bgElev: "#242023",
    bgCard: "#2A2428",
    ink: "#EFEBD8",
    inkMuted: "#A69E93",
    line: "#3A3337",
    lineStrong: "#564C52",
    accent: "#EFEBD8",
    accentFg: "#1B181A",
    ok: "#6CC682",
    warn: "#E5A85C",
    danger: "#EB6F6F",
  },
  {
    id: "oled",
    name: "OLED Pitch Black",
    isDark: true,
    bg: "#000000",
    bgElev: "#0A0A0C",
    bgCard: "#111114",
    ink: "#ECE9DF",
    inkMuted: "#8D8980",
    line: "#222226",
    lineStrong: "#3A3A42",
    accent: "#ECE9DF",
    accentFg: "#000000",
    ok: "#5ED38A",
    warn: "#E8A958",
    danger: "#F06B6B",
  },
  {
    id: "nord",
    name: "Nord Frost",
    isDark: true,
    bg: "#242933",
    bgElev: "#2E3440",
    bgCard: "#353C4A",
    ink: "#ECEFF4",
    inkMuted: "#A3B1C6",
    line: "#434C5E",
    lineStrong: "#5A667D",
    accent: "#88C0D0",
    accentFg: "#1E222A",
    ok: "#A3BE8C",
    warn: "#EBCB8B",
    danger: "#BF616A",
  },
  {
    id: "gruvbox",
    name: "Gruvbox Warm",
    isDark: true,
    bg: "#1D2021",
    bgElev: "#282828",
    bgCard: "#32302F",
    ink: "#EBDBB2",
    inkMuted: "#A89984",
    line: "#3C3836",
    lineStrong: "#57514E",
    accent: "#FABD2F",
    accentFg: "#1D2021",
    ok: "#B8BB26",
    warn: "#FE8019",
    danger: "#FB4934",
  },
  {
    id: "catppuccin",
    name: "Catppuccin Mocha",
    isDark: true,
    bg: "#181825",
    bgElev: "#1E1E2E",
    bgCard: "#262639",
    ink: "#CDD6F4",
    inkMuted: "#9399B2",
    line: "#313244",
    lineStrong: "#45475A",
    accent: "#CBA6F7",
    accentFg: "#181825",
    ok: "#A6E3A1",
    warn: "#F9E2AF",
    danger: "#F38BA8",
  },
];

const DEFAULT_CONFIG: UiCustomization = {
  profile: "everyday",
  themeId: "parchment",
  customPalette: null,
  dockPosition: "left",
  layoutMode: "auto",
  nativeWindowFrame: false,
  closeToTray: true,
  startMinimizedToTray: false,
  customContextMenu: true,
  confirmBeforeTrash: false,
  defaultSearchScope: "all",
  radiusPx: 12,
  tileGapPx: 8,
  activeBorderPx: 1,
  readerFont: "sans",
  readerFontSizePx: 16,
  readerMaxWidthCh: 72,
  autoRestoreSession: false,
  showSplashOnBoot: true,
  shortcuts: { ...DEFAULT_SHORTCUTS },
  topBar: {
    workspaces: false,
    telemetry: false,
    networkStatus: true,
    splitControls: true,
  },
};

function mergeConfig(parsed: Partial<UiCustomization>): UiCustomization {
  return {
    ...structuredClone(DEFAULT_CONFIG),
    ...parsed,
    shortcuts: {
      ...DEFAULT_SHORTCUTS,
      ...(parsed.shortcuts ?? {}),
    },
    topBar: {
      ...DEFAULT_CONFIG.topBar,
      ...(parsed.topBar ?? {}),
    },
  };
}

function loadInitial(): UiCustomization {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return structuredClone(DEFAULT_CONFIG);
    return mergeConfig(JSON.parse(raw) as Partial<UiCustomization>);
  } catch {
    return structuredClone(DEFAULT_CONFIG);
  }
}

export function hexToNormalizedRgb(hex: string): [number, number, number] {
  const clean = hex.replace("#", "").trim();
  const full =
    clean.length === 3
      ? clean
          .split("")
          .map((c) => c + c)
          .join("")
      : clean;
  const num = Number.parseInt(full || "2A2428", 16);
  const r = ((num >> 16) & 255) / 255;
  const g = ((num >> 8) & 255) / 255;
  const b = (num & 255) / 255;
  return [r, g, b];
}

class ThemeController {
  config = $state<UiCustomization>(loadInitial());
  viewportWidth = $state<number>(typeof window !== "undefined" ? window.innerWidth : 1280);
  private portableSaveTimer: ReturnType<typeof setTimeout> | null = null;
  private hydrating = false;

  constructor() {
    if (typeof window !== "undefined") {
      const onResize = () => {
        this.viewportWidth = window.innerWidth;
        if (typeof document !== "undefined") {
          document.documentElement.dataset.mobile = this.isMobile ? "true" : "false";
        }
      };
      window.addEventListener("resize", onResize, { passive: true });
    }
  }

  /** True when ARK should render its thumb-friendly single-pane Mobile / Compact UX. */
  get isMobile(): boolean {
    if (this.config.layoutMode === "mobile") return true;
    if (this.config.layoutMode === "desktop") return false;
    return this.viewportWidth < MOBILE_BREAKPOINT_PX;
  }

  get activePalette(): ThemePalette {
    if (this.config.themeId === "custom" && this.config.customPalette) {
      return this.config.customPalette;
    }
    return BUILTIN_THEMES.find((t) => t.id === this.config.themeId) ?? BUILTIN_THEMES[0];
  }

  get inkRgbNormalized(): [number, number, number] {
    return hexToNormalizedRgb(this.activePalette.ink);
  }

  async hydrateFromPortableConfig() {
    try {
      const raw = await invoke<string | null>("read_portable_config", { key: "ui-settings" });
      if (!raw) {
        void invoke("write_portable_config", {
          key: "ui-settings",
          jsonValue: JSON.stringify(this.config),
        }).catch(() => {});
        void invoke("set_tray_preferences", {
          closeToTray: this.config.closeToTray,
        }).catch(() => {});
        return;
      }
      const parsed = JSON.parse(raw) as Partial<UiCustomization>;
      this.hydrating = true;
      this.config = mergeConfig(parsed);
      this.persistAndApply();
    } catch {
      // Browser preview fallback
    } finally {
      this.hydrating = false;
    }
  }

  private schedulePortableWrite() {
    if (this.hydrating || typeof window === "undefined") return;
    if (this.portableSaveTimer) clearTimeout(this.portableSaveTimer);
    this.portableSaveTimer = setTimeout(() => {
      void invoke("write_portable_config", {
        key: "ui-settings",
        jsonValue: JSON.stringify(this.config),
      }).catch(() => {});
    }, 250);
  }

  persistAndApply() {
    try {
      localStorage.setItem(STORAGE_KEY, JSON.stringify(this.config));
    } catch {
      // Ignore storage quota errors
    }
    this.schedulePortableWrite();
    if (typeof window !== "undefined") {
      void invoke("set_tray_preferences", {
        closeToTray: this.config.closeToTray,
      }).catch(() => {});
    }
    if (typeof document === "undefined") return;
    const p = this.activePalette;
    const root = document.documentElement;
    root.style.colorScheme = p.isDark ? "dark" : "light";
    root.dataset.scheme = p.isDark ? "dark" : "light";
    root.dataset.profile = this.config.profile;
    root.dataset.mobile = this.isMobile ? "true" : "false";
    root.style.setProperty("--ark-bg", p.bg);
    root.style.setProperty("--ark-bg-elev", p.bgElev);
    root.style.setProperty("--ark-bg-card", p.bgCard);
    root.style.setProperty("--ark-ink", p.ink);
    root.style.setProperty("--ark-ink-muted", p.inkMuted);
    root.style.setProperty("--ark-line", p.line);
    root.style.setProperty("--ark-line-strong", p.lineStrong);
    root.style.setProperty("--ark-accent", p.accent);
    root.style.setProperty("--ark-accent-fg", p.accentFg);
    root.style.setProperty("--ark-ok", p.ok);
    root.style.setProperty("--ark-warn", p.warn);
    root.style.setProperty("--ark-danger", p.danger);
    root.style.setProperty("--ark-radius", `${this.config.radiusPx}px`);
    root.style.setProperty(
      "--ark-radius-sm",
      `${Math.max(0, Math.round(this.config.radiusPx * 0.65))}px`,
    );
    root.style.setProperty("--ark-gap", `${this.config.tileGapPx}px`);
    root.style.setProperty("--ark-active-border", `${this.config.activeBorderPx}px`);
    root.style.setProperty("--ark-reader-size", `${this.config.readerFontSizePx}px`);
    root.style.setProperty("--ark-reader-measure", `${this.config.readerMaxWidthCh}ch`);
    const fontStack =
      this.config.readerFont === "serif"
        ? 'Georgia, "Iowan Old Style", "Times New Roman", serif'
        : this.config.readerFont === "mono"
          ? '"JetBrains Mono", "Cascadia Code", Consolas, ui-monospace, monospace'
          : '-apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif';
    root.style.setProperty("--ark-reader-font", fontStack);
  }

  setProfile(profile: UiProfile) {
    this.config.profile = profile;
    if (profile === "operator") {
      this.config.radiusPx = 3;
      this.config.tileGapPx = 6;
      this.config.activeBorderPx = 2;
      this.config.topBar.workspaces = true;
      this.config.topBar.telemetry = true;
      this.config.topBar.splitControls = true;
    } else {
      this.config.radiusPx = 12;
      this.config.tileGapPx = 8;
      this.config.activeBorderPx = 1;
      this.config.topBar.workspaces = false;
      this.config.topBar.telemetry = false;
    }
    this.persistAndApply();
  }

  setLayoutMode(mode: LayoutFormMode) {
    this.config.layoutMode = mode;
    this.persistAndApply();
  }

  setShortcut(action: ShortcutActionId, binding: string) {
    this.config.shortcuts = {
      ...this.config.shortcuts,
      [action]: binding,
    };
    this.persistAndApply();
  }

  resetShortcuts() {
    this.config.shortcuts = { ...DEFAULT_SHORTCUTS };
    this.persistAndApply();
  }

  setTheme(themeId: string) {
    if (
      BUILTIN_THEMES.some((t) => t.id === themeId) ||
      (themeId === "custom" && this.config.customPalette)
    ) {
      this.config.themeId = themeId;
      this.persistAndApply();
    }
  }

  toggleLightDark() {
    this.setTheme(this.activePalette.isDark ? "parchment" : "graphite");
  }

  setDockPosition(pos: DockPosition) {
    this.config.dockPosition = pos;
    this.persistAndApply();
  }

  setReaderFont(font: ReaderFontFamily) {
    this.config.readerFont = font;
    this.persistAndApply();
  }

  async setNativeWindowFrame(enabled: boolean) {
    this.config.nativeWindowFrame = enabled;
    this.persistAndApply();
    try {
      await getCurrentWindow().setDecorations(enabled);
    } catch {
      // Browser preview fallback
    }
  }

  exportDotfileJson(): string {
    return JSON.stringify(
      {
        ark_dotfile_version: 1,
        exported_at: new Date().toISOString(),
        palette: this.activePalette,
        customization: this.config,
      },
      null,
      2,
    );
  }

  importDotfileJson(rawJson: string) {
    const parsed = JSON.parse(rawJson) as {
      palette?: ThemePalette;
      customization?: Partial<UiCustomization>;
    };
    if (parsed.customization) {
      this.config = mergeConfig({
        ...this.config,
        ...parsed.customization,
        shortcuts: {
          ...this.config.shortcuts,
          ...(parsed.customization.shortcuts ?? {}),
        },
        topBar: {
          ...this.config.topBar,
          ...(parsed.customization.topBar ?? {}),
        },
      });
    }
    if (parsed.palette && parsed.palette.bg && parsed.palette.ink) {
      this.config.customPalette = {
        ...parsed.palette,
        id: "custom",
        name: parsed.palette.name || "Custom Dotfile Theme",
      };
      this.config.themeId = "custom";
    }
    this.persistAndApply();
  }

  resetDefaults() {
    this.config = structuredClone(DEFAULT_CONFIG);
    this.persistAndApply();
  }
}

export const themeStore = new ThemeController();
