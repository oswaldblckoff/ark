import { invoke } from "@tauri-apps/api/core";
import { themeStore } from "./theme.svelte";
import type {
  FloatingWindow,
  MiniToolId,
  TileLeaf,
  TileNode,
  TileSplit,
  TileTab,
  ViewKind,
  WorkspaceDesktop,
} from "./types";

const SESSION_KEY = "ark.workspace.session.v2";
const RECENT_DOCS_KEY = "ark.workspace.recentDocs.v1";

export interface RecentDocEntry {
  packageId: string;
  entryPath: string;
  title: string;
  openedAt: number;
}

function loadRecentDocs(): RecentDocEntry[] {
  try {
    const raw = localStorage.getItem(RECENT_DOCS_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw) as unknown;
    if (!Array.isArray(parsed)) return [];
    return parsed
      .filter(
        (x): x is RecentDocEntry =>
          typeof x === "object" &&
          x !== null &&
          typeof (x as RecentDocEntry).packageId === "string" &&
          typeof (x as RecentDocEntry).entryPath === "string" &&
          typeof (x as RecentDocEntry).title === "string",
      )
      .slice(0, 6);
  } catch {
    return [];
  }
}

let nextUid = 1;
let topZ = 20;
export function uid(prefix = "id"): string {
  nextUid += 1;
  return `${prefix}_${Date.now().toString(36)}_${nextUid.toString(36)}`;
}

export const VIEW_META: Record<ViewKind, { title: string; icon: string }> = {
  bridge: { title: "ARK Bridge", icon: "nav-library" },
  library: { title: "Library", icon: "nav-library" },
  reader: { title: "Reader", icon: "src-book" },
  atlas: { title: "Offline Maps", icon: "map-layers" },
  vault: { title: "Vault & Clipper", icon: "nav-vault" },
  learn: { title: "ARK Learn", icon: "nav-learn" },
  toolbox: { title: "Toolbox", icon: "nav-toolbox" },
  packages: { title: "Packages & Mirrors", icon: "nav-packages" },
  porter: { title: "ARK Porter", icon: "nav-porter" },
  console: { title: "ARK Console", icon: "tool-cyber" },
  settings: { title: "Settings", icon: "nav-settings" },
};

const MINI_APP_FLOAT_SIZES: Record<MiniToolId, [number, number]> = {
  player: [420, 560],
  timer: [340, 390],
  calc: [370, 520],
  units: [460, 440],
  cyber: [520, 490],
  radix: [440, 420],
  ref: [500, 480],
};

export function createTab(
  kind: ViewKind,
  opts: {
    title?: string;
    icon?: string;
    packageId?: string;
    entryPath?: string;
    notePath?: string;
    initialQuery?: string;
    subTab?: "documents" | "graph";
    miniTool?: MiniToolId;
  } = {},
): TileTab {
  const meta = VIEW_META[kind];
  const history =
    kind === "reader" && opts.packageId && opts.entryPath !== undefined
      ? [{ packageId: opts.packageId, entryPath: opts.entryPath, title: opts.title }]
      : [];
  return {
    id: uid("tab"),
    kind,
    title: opts.title ?? meta.title,
    icon: opts.icon ?? meta.icon,
    packageId: opts.packageId,
    entryPath: opts.entryPath,
    notePath: opts.notePath,
    initialQuery: opts.initialQuery,
    subTab: opts.subTab,
    miniTool: opts.miniTool,
    history,
    historyIndex: history.length - 1,
  };
}

function createFreshDesktop(index: number, kind: ViewKind = "bridge"): WorkspaceDesktop {
  const tab = createTab(kind);
  const leafId = uid("leaf");
  return {
    index,
    label: String(index + 1),
    root: {
      type: "leaf",
      id: leafId,
      tabs: [tab],
      activeTabId: tab.id,
    },
    activeLeafId: leafId,
    zoomedLeafId: null,
    floating: [],
  };
}

export function collectLeaves(node: TileNode, acc: TileLeaf[] = []): TileLeaf[] {
  if (node.type === "leaf") {
    acc.push(node);
  } else {
    collectLeaves(node.first, acc);
    collectLeaves(node.second, acc);
  }
  return acc;
}

function findLeaf(node: TileNode, leafId: string): TileLeaf | null {
  if (node.type === "leaf") return node.id === leafId ? node : null;
  return findLeaf(node.first, leafId) ?? findLeaf(node.second, leafId);
}

function replaceLeafWithSplit(
  node: TileNode,
  targetLeafId: string,
  newSplit: TileSplit,
): TileNode {
  if (node.type === "leaf") {
    return node.id === targetLeafId ? newSplit : node;
  }
  return {
    ...node,
    first: replaceLeafWithSplit(node.first, targetLeafId, newSplit),
    second: replaceLeafWithSplit(node.second, targetLeafId, newSplit),
  };
}

function removeLeafFromTree(node: TileNode, targetLeafId: string): TileNode | null {
  if (node.type === "leaf") {
    return node.id === targetLeafId ? null : node;
  }
  const nextFirst = removeLeafFromTree(node.first, targetLeafId);
  const nextSecond = removeLeafFromTree(node.second, targetLeafId);
  if (!nextFirst && !nextSecond) return null;
  if (!nextFirst) return nextSecond;
  if (!nextSecond) return nextFirst;
  return { ...node, first: nextFirst, second: nextSecond };
}

function updateSplitRatioInTree(node: TileNode, splitId: string, ratio: number): TileNode {
  if (node.type === "leaf") return node;
  if (node.id === splitId) {
    return { ...node, ratio: Math.min(0.85, Math.max(0.15, ratio)) };
  }
  return {
    ...node,
    first: updateSplitRatioInTree(node.first, splitId, ratio),
    second: updateSplitRatioInTree(node.second, splitId, ratio),
  };
}

export interface SavedSessionSummary {
  tileCount: number;
  tabTitles: string[];
  desktops: WorkspaceDesktop[];
  activeWorkspaceIndex: number;
}

export type StageDropZone = "center" | "left" | "right" | "top" | "bottom" | "float";

export interface PointerTabDrag {
  fromLeafId: string;
  tabId: string;
  title: string;
  icon: string;
  clientX: number;
  clientY: number;
  hoverTabTarget: { leafId: string; insertIndex: number; highlightTabId?: string; side?: "left" | "right" } | null;
  hoverStageTarget: { leafId: string; zone: StageDropZone } | null;
}

function readStoredSession(): SavedSessionSummary | null {
  try {
    const raw = localStorage.getItem(SESSION_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as {
      desktops?: WorkspaceDesktop[];
      activeWorkspaceIndex?: number;
    };
    if (!Array.isArray(parsed.desktops) || parsed.desktops.length !== 4) return null;
    for (const d of parsed.desktops) {
      if (!Array.isArray(d.floating)) d.floating = [];
    }
    const allTabs = parsed.desktops.flatMap((d) => [
      ...collectLeaves(d.root).flatMap((l) => l.tabs),
      ...d.floating.map((f) => f.tab),
    ]);
    const nonBridge = allTabs.filter((t) => t.kind !== "bridge");
    if (nonBridge.length === 0) return null;
    return {
      tileCount: parsed.desktops.reduce(
        (s, d) => s + collectLeaves(d.root).length + d.floating.length,
        0,
      ),
      tabTitles: nonBridge.slice(0, 4).map((t) => t.title),
      desktops: parsed.desktops,
      activeWorkspaceIndex: parsed.activeWorkspaceIndex ?? 0,
    };
  } catch {
    return null;
  }
}

class WorkspaceController {
  desktops = $state<WorkspaceDesktop[]>([
    createFreshDesktop(0, "bridge"),
    createFreshDesktop(1, "bridge"),
    createFreshDesktop(2, "bridge"),
    createFreshDesktop(3, "bridge"),
  ]);
  activeWorkspaceIndex = $state<number>(0);
  zenMode = $state<boolean>(false);
  pendingSession = $state<SavedSessionSummary | null>(null);
  pointerDrag = $state<PointerTabDrag | null>(null);
  recentDocs = $state<RecentDocEntry[]>(loadRecentDocs());
  private portableSaveTimer: ReturnType<typeof setTimeout> | null = null;

  recordRecentDoc(packageId: string, entryPath: string, title: string) {
    const cleanTitle = (title || entryPath || packageId).trim();
    const key = `${packageId}|${entryPath}`;
    const next: RecentDocEntry[] = [
      { packageId, entryPath, title: cleanTitle, openedAt: Date.now() },
      ...this.recentDocs.filter((d) => `${d.packageId}|${d.entryPath}` !== key),
    ].slice(0, 6);
    this.recentDocs = next;
    try {
      localStorage.setItem(RECENT_DOCS_KEY, JSON.stringify(next));
    } catch {}
  }

  constructor() {
    const stored = readStoredSession();
    if (stored) {
      if (themeStore.config.autoRestoreSession) {
        this.desktops = stored.desktops;
        this.activeWorkspaceIndex = stored.activeWorkspaceIndex;
      } else {
        this.pendingSession = stored;
      }
    }
  }

  get currentDesktop(): WorkspaceDesktop {
    return this.desktops[this.activeWorkspaceIndex] ?? this.desktops[0];
  }

  get activeLeaf(): TileLeaf {
    const d = this.currentDesktop;
    return findLeaf(d.root, d.activeLeafId) ?? collectLeaves(d.root)[0];
  }

  get activeTab(): TileTab {
    const leaf = this.activeLeaf;
    return leaf.tabs.find((t) => t.id === leaf.activeTabId) ?? leaf.tabs[0];
  }

  get hasMultipleWorkspacesInUse(): boolean {
    return this.desktops.some(
      (d, idx) =>
        idx > 0 &&
        (d.floating.length > 0 ||
          collectLeaves(d.root).some((l) => l.tabs.some((t) => t.kind !== "bridge"))),
    );
  }

  async hydrateFromPortableConfig() {
    try {
      const raw = await invoke<string | null>("read_portable_config", {
        key: "workspace-session",
      });
      if (!raw) return;
      const parsed = JSON.parse(raw) as {
        desktops?: WorkspaceDesktop[];
        activeWorkspaceIndex?: number;
      };
      if (!Array.isArray(parsed.desktops) || parsed.desktops.length !== 4) return;
      for (const d of parsed.desktops) {
        if (!Array.isArray(d.floating)) d.floating = [];
      }
      if (themeStore.config.autoRestoreSession) {
        this.desktops = parsed.desktops;
        this.activeWorkspaceIndex = parsed.activeWorkspaceIndex ?? 0;
        this.pendingSession = null;
      } else {
        const allTabs = parsed.desktops.flatMap((d) => [
          ...collectLeaves(d.root).flatMap((l) => l.tabs),
          ...d.floating.map((f) => f.tab),
        ]);
        const nonBridge = allTabs.filter((t) => t.kind !== "bridge");
        if (nonBridge.length > 0) {
          this.pendingSession = {
            tileCount: parsed.desktops.reduce(
              (s, d) => s + collectLeaves(d.root).length + d.floating.length,
              0,
            ),
            tabTitles: nonBridge.slice(0, 4).map((t) => t.title),
            desktops: parsed.desktops,
            activeWorkspaceIndex: parsed.activeWorkspaceIndex ?? 0,
          };
        }
      }
    } catch {
      // Browser preview fallback
    }
  }

  saveSession() {
    const serialized = JSON.stringify({
      desktops: this.desktops,
      activeWorkspaceIndex: this.activeWorkspaceIndex,
    });
    try {
      localStorage.setItem(SESSION_KEY, serialized);
    } catch {}
    if (this.portableSaveTimer) clearTimeout(this.portableSaveTimer);
    this.portableSaveTimer = setTimeout(() => {
      void invoke("write_portable_config", {
        key: "workspace-session",
        jsonValue: serialized,
      }).catch(() => {});
    }, 300);
  }

  restorePendingSession() {
    if (!this.pendingSession) return;
    this.desktops = this.pendingSession.desktops;
    this.activeWorkspaceIndex = this.pendingSession.activeWorkspaceIndex;
    this.pendingSession = null;
    this.saveSession();
  }

  dismissPendingSession() {
    this.pendingSession = null;
  }

  switchWorkspace(index: number) {
    if (index >= 0 && index < this.desktops.length) {
      this.activeWorkspaceIndex = index;
      this.saveSession();
    }
  }

  focusLeaf(leafId: string) {
    this.currentDesktop.activeLeafId = leafId;
  }

  openView(
    kind: ViewKind,
    opts: {
      title?: string;
      icon?: string;
      packageId?: string;
      entryPath?: string;
      notePath?: string;
      initialQuery?: string;
      subTab?: "documents" | "graph";
      miniTool?: MiniToolId;
      inNewTab?: boolean;
      inSplit?: "row" | "col";
      inFloating?: boolean;
    } = {},
  ) {
    if (opts.inFloating) {
      if (kind === "toolbox" && opts.miniTool) {
        const existingFloat = this.findFloatingByMiniTool(opts.miniTool);
        if (existingFloat) {
          this.focusFloating(existingFloat.id);
          return;
        }
        const [fw, fh] = MINI_APP_FLOAT_SIZES[opts.miniTool] ?? [460, 440];
        this.spawnFloatingTab(createTab(kind, opts), undefined, undefined, fw, fh);
        return;
      }
      this.spawnFloatingTab(createTab(kind, opts));
      return;
    }

    const desktop = this.currentDesktop;
    const allLeaves = collectLeaves(desktop.root);

    const matchesTab = (t: TileTab): boolean =>
      t.kind === kind &&
      (kind !== "reader" ||
        (t.packageId === opts.packageId && t.entryPath === opts.entryPath)) &&
      (kind !== "toolbox" || (t.miniTool ?? null) === (opts.miniTool ?? null));

    // Deduplicate across ALL leaves on the current desktop unless user explicitly asked for a new tab
    if (!opts.inNewTab) {
      for (const candidateLeaf of allLeaves) {
        const existing = candidateLeaf.tabs.find(matchesTab);
        if (existing) {
          if (opts.notePath !== undefined) existing.notePath = opts.notePath;
          if (opts.initialQuery !== undefined) existing.initialQuery = opts.initialQuery;
          if (opts.subTab !== undefined) existing.subTab = opts.subTab;
          if (opts.miniTool !== undefined) existing.miniTool = opts.miniTool;
          candidateLeaf.activeTabId = existing.id;
          desktop.activeLeafId = candidateLeaf.id;
          this.saveSession();
          return;
        }
      }
    }

    if (opts.inSplit) {
      // If another split pane already exists on this desktop, open into it instead of endlessly slicing
      const otherLeaf = allLeaves.find((l) => l.id !== this.activeLeaf.id);
      if (otherLeaf && !opts.inNewTab) {
        const tab = createTab(kind, opts);
        otherLeaf.tabs.push(tab);
        otherLeaf.activeTabId = tab.id;
        desktop.activeLeafId = otherLeaf.id;
        this.saveSession();
        return;
      }
      const tab = createTab(kind, opts);
      this.splitLeaf(this.activeLeaf.id, opts.inSplit, tab);
      return;
    }

    const leaf = this.activeLeaf;
    if (!opts.inNewTab) {
      const cur = this.activeTab;
      if (cur && cur.kind === "bridge") {
        const replacement = createTab(kind, opts);
        const idx = leaf.tabs.findIndex((t) => t.id === cur.id);
        leaf.tabs[idx] = replacement;
        leaf.activeTabId = replacement.id;
        this.saveSession();
        return;
      }
    }

    const tab = createTab(kind, opts);
    leaf.tabs.push(tab);
    leaf.activeTabId = tab.id;
    this.saveSession();
  }

  openDocument(
    packageId: string,
    entryPath: string,
    title?: string,
    mode: "current" | "tab" | "split" | "float" = "current",
  ) {
    this.recordRecentDoc(packageId, entryPath, title ?? (entryPath || packageId));
    if (mode === "float") {
      this.openView("reader", {
        packageId,
        entryPath,
        title: title ?? (entryPath || packageId),
        inFloating: true,
      });
      return;
    }

    const desktop = this.currentDesktop;
    const allLeaves = collectLeaves(desktop.root);

    // 1. If this exact document is already open anywhere on the current desktop, focus it!
    for (const leaf of allLeaves) {
      const exact = leaf.tabs.find(
        (t) => t.kind === "reader" && t.packageId === packageId && t.entryPath === entryPath,
      );
      if (exact) {
        leaf.activeTabId = exact.id;
        desktop.activeLeafId = leaf.id;
        this.saveSession();
        return;
      }
    }

    const navigateReaderTab = (leaf: TileLeaf, readerTab: TileTab) => {
      const trimmedHistory = readerTab.history.slice(0, readerTab.historyIndex + 1);
      trimmedHistory.push({ packageId, entryPath, title });
      readerTab.history = trimmedHistory;
      readerTab.historyIndex = trimmedHistory.length - 1;
      readerTab.packageId = packageId;
      readerTab.entryPath = entryPath;
      if (title) readerTab.title = title;
      leaf.activeTabId = readerTab.id;
      desktop.activeLeafId = leaf.id;
      this.saveSession();
    };

    // 2. For split mode: reuse an existing reader in another pane if present, else split cleanly
    if (mode === "split") {
      const otherLeaf = allLeaves.find((l) => l.id !== this.activeLeaf.id);
      if (otherLeaf) {
        const existingReader = otherLeaf.tabs.find((t) => t.kind === "reader");
        if (existingReader) {
          navigateReaderTab(otherLeaf, existingReader);
          return;
        }
      }
      this.openView("reader", {
        packageId,
        entryPath,
        title: title ?? (entryPath || packageId),
        inSplit: "row",
      });
      return;
    }

    // 3. For normal click ("current"): reuse active reader OR an existing reader tab on this desktop
    if (mode === "current") {
      const cur = this.activeTab;
      if (cur && cur.kind === "reader") {
        navigateReaderTab(this.activeLeaf, cur);
        return;
      }
      const existingInActive = this.activeLeaf.tabs.find((t) => t.kind === "reader");
      if (existingInActive) {
        navigateReaderTab(this.activeLeaf, existingInActive);
        return;
      }
      for (const leaf of allLeaves) {
        const existingReader = leaf.tabs.find((t) => t.kind === "reader");
        if (existingReader) {
          navigateReaderTab(leaf, existingReader);
          return;
        }
      }
    }

    this.openView("reader", {
      packageId,
      entryPath,
      title: title ?? (entryPath || packageId),
      inNewTab: mode === "tab",
    });
  }

  navigateHistory(delta: -1 | 1) {
    const tab = this.activeTab;
    if (!tab || tab.kind !== "reader" || tab.history.length === 0) return;
    const nextIdx = tab.historyIndex + delta;
    if (nextIdx < 0 || nextIdx >= tab.history.length) return;
    tab.historyIndex = nextIdx;
    const item = tab.history[nextIdx];
    tab.packageId = item.packageId;
    tab.entryPath = item.entryPath;
    if (item.title) tab.title = item.title;
    this.saveSession();
  }

  updateTabTitle(tabId: string, title: string) {
    const d = this.currentDesktop;
    for (const leaf of collectLeaves(d.root)) {
      const t = leaf.tabs.find((x) => x.id === tabId);
      if (t && t.title !== title) {
        t.title = title;
        if (t.history[t.historyIndex]) {
          t.history[t.historyIndex].title = title;
        }
        this.saveSession();
        return;
      }
    }
    for (const d of this.desktops) {
      const fl = d.floating.find((f) => f.tab.id === tabId);
      if (fl && fl.tab.title !== title) {
        fl.tab.title = title;
        this.saveSession();
        return;
      }
    }
  }

  /** Reorders a tab within a tab bar or moves it to a specific slot in another tile's tab bar. */
  reorderOrMoveTab(fromLeafId: string, tabId: string, toLeafId: string, insertIndex: number) {
    const d = this.currentDesktop;
    const srcLeaf = findLeaf(d.root, fromLeafId);
    const dstLeaf = findLeaf(d.root, toLeafId);
    if (!srcLeaf || !dstLeaf) return;

    const oldIdx = srcLeaf.tabs.findIndex((t) => t.id === tabId);
    if (oldIdx < 0) return;

    if (fromLeafId === toLeafId) {
      const [moved] = srcLeaf.tabs.splice(oldIdx, 1);
      const adjusted = oldIdx < insertIndex ? insertIndex - 1 : insertIndex;
      const bounded = Math.max(0, Math.min(srcLeaf.tabs.length, adjusted));
      srcLeaf.tabs.splice(bounded, 0, moved);
      srcLeaf.activeTabId = moved.id;
      this.saveSession();
      return;
    }

    const movedTab = structuredClone($state.snapshot(srcLeaf.tabs[oldIdx]));
    srcLeaf.tabs.splice(oldIdx, 1);
    if (srcLeaf.tabs.length === 0) {
      const pruned = removeLeafFromTree(d.root, fromLeafId);
      if (pruned) d.root = pruned;
    } else if (srcLeaf.activeTabId === tabId) {
      srcLeaf.activeTabId = srcLeaf.tabs[Math.max(0, oldIdx - 1)].id;
    }

    const refreshedDst = findLeaf(d.root, toLeafId);
    if (!refreshedDst) return;
    const bounded = Math.max(0, Math.min(refreshedDst.tabs.length, insertIndex));
    refreshedDst.tabs.splice(bounded, 0, movedTab);
    refreshedDst.activeTabId = movedTab.id;
    d.activeLeafId = refreshedDst.id;
    this.saveSession();
  }

  /** Detaches an existing tile tab into a movable, resizable Inner Floating Window! */
  popOutTabToFloating(leafId: string, tabId: string, x?: number, y?: number) {
    const d = this.currentDesktop;
    const leaf = findLeaf(d.root, leafId);
    if (!leaf) return;
    const idx = leaf.tabs.findIndex((t) => t.id === tabId);
    if (idx < 0) return;

    const detached = structuredClone($state.snapshot(leaf.tabs[idx]));
    this.closeTab(leafId, tabId);
    this.spawnFloatingTab(detached, x, y);
  }

  spawnFloatingTab(tab: TileTab, x?: number, y?: number, width = 520, height = 430) {
    const d = this.currentDesktop;
    topZ += 1;
    const offset = (d.floating.length % 5) * 26;
    const win: FloatingWindow = {
      id: uid("float"),
      tab,
      x: x ?? 120 + offset,
      y: y ?? 72 + offset,
      width,
      height,
      zIndex: topZ,
    };
    d.floating.push(win);
    this.saveSession();
  }

  get visibleFloatingWindows(): FloatingWindow[] {
    const cur = this.currentDesktop.floating;
    const seen = new Set(cur.map((w) => w.id));
    const pinnedFromOthers: FloatingWindow[] = [];
    for (const d of this.desktops) {
      if (d === this.currentDesktop) continue;
      for (const w of d.floating) {
        if (w.pinned && !seen.has(w.id)) {
          seen.add(w.id);
          pinnedFromOthers.push(w);
        }
      }
    }
    return [...cur, ...pinnedFromOthers];
  }

  private findFloatingByMiniTool(miniTool: MiniToolId): FloatingWindow | null {
    for (const w of this.visibleFloatingWindows) {
      if (w.tab.kind === "toolbox" && w.tab.miniTool === miniTool) return w;
    }
    return null;
  }

  private findFloatingAcrossDesktops(
    winId: string,
  ): { desktop: WorkspaceDesktop; index: number; win: FloatingWindow } | null {
    for (const d of this.desktops) {
      const idx = d.floating.findIndex((f) => f.id === winId);
      if (idx >= 0) {
        return { desktop: d, index: idx, win: d.floating[idx] };
      }
    }
    return null;
  }

  togglePinFloating(winId: string) {
    const found = this.findFloatingAcrossDesktops(winId);
    if (!found) return;
    found.win.pinned = !found.win.pinned;
    this.saveSession();
  }

  focusFloating(winId: string) {
    const found = this.findFloatingAcrossDesktops(winId);
    if (found) {
      topZ += 1;
      found.win.zIndex = topZ;
    }
  }

  dockFloatingBackToTile(winId: string, asSplit = false) {
    const found = this.findFloatingAcrossDesktops(winId);
    if (!found) return;
    const [win] = found.desktop.floating.splice(found.index, 1);
    const tab = structuredClone($state.snapshot(win.tab));
    if (asSplit) {
      this.splitLeaf(this.activeLeaf.id, "row", tab);
    } else {
      const leaf = this.activeLeaf;
      leaf.tabs.push(tab);
      leaf.activeTabId = tab.id;
      this.saveSession();
    }
  }

  closeFloating(winId: string) {
    const found = this.findFloatingAcrossDesktops(winId);
    if (found) {
      found.desktop.floating.splice(found.index, 1);
      this.saveSession();
    }
  }

  splitLeaf(leafId: string, direction: "row" | "col", initialTab?: TileTab, placeFirst = false) {
    const d = this.currentDesktop;
    const target = findLeaf(d.root, leafId);
    if (!target) return;

    const tab = initialTab ?? createTab("bridge");
    const newLeaf: TileLeaf = {
      type: "leaf",
      id: uid("leaf"),
      tabs: [tab],
      activeTabId: tab.id,
    };
    const splitNode: TileSplit = {
      type: "split",
      id: uid("split"),
      direction,
      ratio: 0.5,
      first: placeFirst ? newLeaf : structuredClone($state.snapshot(target)),
      second: placeFirst ? structuredClone($state.snapshot(target)) : newLeaf,
    };

    d.root = replaceLeafWithSplit(d.root, leafId, splitNode);
    d.activeLeafId = newLeaf.id;
    d.zoomedLeafId = null;
    this.saveSession();
  }

  closeTab(leafId: string, tabId: string) {
    const d = this.currentDesktop;
    const leaf = findLeaf(d.root, leafId);
    if (!leaf) return;

    const idx = leaf.tabs.findIndex((t) => t.id === tabId);
    if (idx < 0) return;
    leaf.tabs.splice(idx, 1);

    if (leaf.tabs.length > 0) {
      if (leaf.activeTabId === tabId) {
        leaf.activeTabId = leaf.tabs[Math.max(0, idx - 1)].id;
      }
      this.saveSession();
      return;
    }

    this.closeLeaf(leafId);
  }

  duplicateTab(leafId: string, tabId: string) {
    const d = this.currentDesktop;
    const leaf = findLeaf(d.root, leafId);
    if (!leaf) return;
    const idx = leaf.tabs.findIndex((t) => t.id === tabId);
    if (idx < 0) return;
    const copy = structuredClone($state.snapshot(leaf.tabs[idx]));
    copy.id = uid("tab");
    leaf.tabs.splice(idx + 1, 0, copy);
    leaf.activeTabId = copy.id;
    d.activeLeafId = leaf.id;
    this.saveSession();
  }

  closeOtherTabs(leafId: string, keepTabId: string) {
    const d = this.currentDesktop;
    const leaf = findLeaf(d.root, leafId);
    if (!leaf) return;
    const kept = leaf.tabs.find((t) => t.id === keepTabId);
    if (!kept) return;
    leaf.tabs = [kept];
    leaf.activeTabId = kept.id;
    d.activeLeafId = leaf.id;
    this.saveSession();
  }

  closeLeaf(leafId: string) {
    const d = this.currentDesktop;
    const nextRoot = removeLeafFromTree(d.root, leafId);
    if (!nextRoot) {
      const fresh = createFreshDesktop(d.index, "bridge");
      d.root = fresh.root;
      d.activeLeafId = fresh.activeLeafId;
      d.zoomedLeafId = null;
    } else {
      d.root = nextRoot;
      const remaining = collectLeaves(d.root);
      if (!remaining.some((l) => l.id === d.activeLeafId)) {
        d.activeLeafId = remaining[0].id;
      }
      if (d.zoomedLeafId === leafId) d.zoomedLeafId = null;
    }
    this.saveSession();
  }

  setSplitRatio(splitId: string, ratio: number) {
    const d = this.currentDesktop;
    d.root = updateSplitRatioInTree(d.root, splitId, ratio);
  }

  toggleZoomLeaf(leafId?: string) {
    const d = this.currentDesktop;
    const targetId = leafId ?? d.activeLeafId;
    d.zoomedLeafId = d.zoomedLeafId === targetId ? null : targetId;
  }

  cycleFocus(delta: 1 | -1) {
    const d = this.currentDesktop;
    const leaves = collectLeaves(d.root);
    if (leaves.length <= 1) return;
    const idx = leaves.findIndex((l) => l.id === d.activeLeafId);
    const next = (idx + delta + leaves.length) % leaves.length;
    d.activeLeafId = leaves[next].id;
  }

  dropTabOnTarget(
    fromLeafId: string,
    tabId: string,
    targetLeafId: string,
    zone: StageDropZone,
    dropX?: number,
    dropY?: number,
  ) {
    if (zone === "float") {
      this.popOutTabToFloating(
        fromLeafId,
        tabId,
        dropX !== undefined ? Math.max(20, dropX - 180) : undefined,
        dropY !== undefined ? Math.max(44, dropY - 16) : undefined,
      );
      return;
    }

    if (zone === "center") {
      if (fromLeafId === targetLeafId) {
        this.popOutTabToFloating(
          fromLeafId,
          tabId,
          dropX !== undefined ? Math.max(20, dropX - 180) : undefined,
          dropY !== undefined ? Math.max(44, dropY - 16) : undefined,
        );
        return;
      }
      const dst = findLeaf(this.currentDesktop.root, targetLeafId);
      if (dst) {
        this.reorderOrMoveTab(fromLeafId, tabId, targetLeafId, dst.tabs.length);
      }
      return;
    }

    const d = this.currentDesktop;
    const srcLeaf = findLeaf(d.root, fromLeafId);
    const dstLeaf = findLeaf(d.root, targetLeafId);
    if (!srcLeaf || !dstLeaf) return;

    const tabIdx = srcLeaf.tabs.findIndex((t) => t.id === tabId);
    if (tabIdx < 0) return;
    const movedTab = structuredClone($state.snapshot(srcLeaf.tabs[tabIdx]));

    if (fromLeafId === targetLeafId && srcLeaf.tabs.length <= 1) {
      // Allow splitting even when dragging the sole open tab in a pane!
      const freshHome = createTab("bridge");
      srcLeaf.tabs = [freshHome];
      srcLeaf.activeTabId = freshHome.id;
      const dir = zone === "left" || zone === "right" ? "row" : "col";
      const placeFirst = zone === "left" || zone === "top";
      this.splitLeaf(srcLeaf.id, dir, movedTab, placeFirst);
      this.saveSession();
      return;
    }

    srcLeaf.tabs.splice(tabIdx, 1);
    if (srcLeaf.tabs.length === 0) {
      const pruned = removeLeafFromTree(d.root, fromLeafId);
      if (pruned) d.root = pruned;
    } else if (srcLeaf.activeTabId === tabId) {
      srcLeaf.activeTabId = srcLeaf.tabs[Math.max(0, tabIdx - 1)].id;
    }

    const refreshedTarget = findLeaf(d.root, targetLeafId);
    if (!refreshedTarget) return;

    const dir = zone === "left" || zone === "right" ? "row" : "col";
    const placeFirst = zone === "left" || zone === "top";
    this.splitLeaf(refreshedTarget.id, dir, movedTab, placeFirst);
    this.saveSession();
  }
}

export const workspaceStore = new WorkspaceController();
