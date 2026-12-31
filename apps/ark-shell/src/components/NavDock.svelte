<script lang="ts">
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { EngineSnapshot, MotionTier, ResourceMode, ViewKind } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";

  interface Props {
    motionTier: MotionTier;
    dueCardCount: number;
    snapshot?: EngineSnapshot | null;
    onChangeResourceMode?: (mode: ResourceMode) => void;
  }

  let {
    motionTier,
    dueCardCount,
    snapshot = null,
    onChangeResourceMode,
  }: Props = $props();

  let showMobileMore = $state(false);

  interface NavItemDef {
    kind: ViewKind;
    label: string;
    hint: string;
    icon: string;
    badge?: () => number;
  }

  interface NavGroupDef {
    id: string;
    title: string;
    items: NavItemDef[];
  }

  const NAV_GROUPS: NavGroupDef[] = [
    {
      id: "knowledge",
      title: "Knowledge",
      items: [
        {
          kind: "library",
          label: "Library",
          hint: "Search documents, books & living Knowledge Graph",
          icon: "nav-library",
        },
        {
          kind: "vault",
          label: "Vault",
          hint: "Personal Markdown notes, nested folders & web clips",
          icon: "nav-vault",
        },
        {
          kind: "atlas",
          label: "Offline Maps",
          hint: "Zero-copy PMTiles vector maps & geo pins",
          icon: "map-layers",
        },
      ],
    },
    {
      id: "tools",
      title: "Study & Tools",
      items: [
        {
          kind: "learn",
          label: "Learn",
          hint: "Spaced-repetition flashcards & offline courses",
          icon: "nav-learn",
          badge: () => dueCardCount,
        },
        {
          kind: "toolbox",
          label: "Toolbox",
          hint: "Offline calculator, unit converter & mini-apps",
          icon: "nav-toolbox",
        },
      ],
    },
    {
      id: "system",
      title: "System",
      items: [
        {
          kind: "packages",
          label: "Catalog",
          hint: "Download offline encyclopaedias, docs & maps",
          icon: "nav-packages",
        },
        {
          kind: "porter",
          label: "Porter",
          hint: "Send or receive ARK bundles (USB, Wi-Fi, ESP32)",
          icon: "nav-porter",
        },
        {
          kind: "settings",
          label: "Settings",
          hint: "Storage folder, themes & reading comfort",
          icon: "nav-settings",
        },
      ],
    },
  ];

  const MOBILE_PRIMARY: { kind: ViewKind; label: string; icon: string; badge?: () => number }[] = [
    { kind: "library", label: "Library", icon: "nav-library" },
    { kind: "vault", label: "Vault", icon: "nav-vault" },
    { kind: "atlas", label: "Maps", icon: "map-layers" },
    { kind: "learn", label: "Learn", icon: "nav-learn", badge: () => dueCardCount },
  ];

  const MOBILE_MORE_ITEMS: { kind: ViewKind; label: string; desc: string; icon: string }[] = [
    {
      kind: "toolbox",
      label: "Toolbox",
      desc: "Calculator, units & cyber tools",
      icon: "nav-toolbox",
    },
    {
      kind: "packages",
      label: "Catalog & Mirrors",
      desc: "Download wikis, books & maps",
      icon: "nav-packages",
    },
    {
      kind: "porter",
      label: "ARK Porter",
      desc: "USB, Wi-Fi & ESP32 transfer",
      icon: "nav-porter",
    },
    {
      kind: "settings",
      label: "Settings",
      desc: "Themes, hotkeys, tray & folder",
      icon: "nav-settings",
    },
    {
      kind: "console",
      label: "ARK Console",
      desc: "Command terminal & diagnostics",
      icon: "tool-cyber",
    },
    {
      kind: "bridge",
      label: "Home Bridge",
      desc: "Overview, bookmarks & recent notes",
      icon: "logo-mark",
    },
  ];

  const activeKind = $derived(workspaceStore.activeTab?.kind ?? "bridge");
  const isMoreKindActive = $derived(
    ["toolbox", "packages", "porter", "settings", "console"].includes(activeKind),
  );
  const pos = $derived(themeStore.config.dockPosition);
  let expandedLeft = $state(
    typeof localStorage !== "undefined" && localStorage.getItem("ark.dock.expanded") === "1",
  );

  function toggleExpandedLeft() {
    expandedLeft = !expandedLeft;
    try {
      localStorage.setItem("ark.dock.expanded", expandedLeft ? "1" : "0");
    } catch {}
  }

  function handleNavClick(e: MouseEvent, kind: ViewKind) {
    if (!themeStore.isMobile && e.shiftKey) {
      workspaceStore.openView(kind, { inSplit: "row" });
    } else if (!themeStore.isMobile && (e.ctrlKey || e.metaKey || e.button === 1)) {
      workspaceStore.openView(kind, { inNewTab: true });
    } else {
      workspaceStore.openView(kind);
    }
  }

  function pickMobileView(kind: ViewKind) {
    showMobileMore = false;
    workspaceStore.openView(kind);
  }
</script>

{#if themeStore.isMobile && !workspaceStore.zenMode}
  {#if showMobileMore}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="m-sheet-backdrop" onclick={() => (showMobileMore = false)}></div>
    <div class="m-more-sheet" role="dialog" aria-label="More ARK Modules">
      <div class="sheet-handle"></div>
      <div class="sheet-head">
        <strong>ARK Modules &amp; Tools</strong>
        <button
          type="button"
          class="sheet-x"
          onclick={() => (showMobileMore = false)}
          aria-label="Close"
        >
          <ArkIcon name="ui-close" size={15} motionTier="off" />
        </button>
      </div>

      <div class="m-grid">
        {#each MOBILE_MORE_ITEMS as mItem}
          <button
            type="button"
            class={["m-card", activeKind === mItem.kind && "active"]}
            onclick={() => pickMobileView(mItem.kind)}
          >
            <ArkIcon name={mItem.icon} size={20} {motionTier} />
            <div class="m-card-txt">
              <strong>{mItem.label}</strong>
              <span>{mItem.desc}</span>
            </div>
          </button>
        {/each}
      </div>

      {#if snapshot && onChangeResourceMode}
        <div class="m-power-strip">
          <span class="m-power-lbl">Power Mode</span>
          <div class="m-power-btns">
            {#each [
              { id: "eco", label: "Battery", icon: "mode-eco" },
              { id: "balanced", label: "Balanced", icon: "mode-balanced" },
              { id: "performance", label: "Speed", icon: "mode-performance" },
            ] as p}
              <button
                type="button"
                class={["m-pow-btn", snapshot.resource_mode === p.id && "active"]}
                onclick={() => onChangeResourceMode(p.id as ResourceMode)}
              >
                <ArkIcon name={p.icon} size={13} {motionTier} />
                {p.label}
              </button>
            {/each}
          </div>
        </div>
      {/if}
    </div>
  {/if}

  <nav class="mobile-bottom-bar" aria-label="Mobile Navigation">
    {#each MOBILE_PRIMARY as tab}
      <button
        type="button"
        class={[
          "m-tab-btn",
          (activeKind === tab.kind ||
            (tab.kind === "library" && activeKind === "reader")) &&
            !showMobileMore &&
            "active",
        ]}
        onclick={() => pickMobileView(tab.kind)}
      >
        <span class="m-icon-wrap">
          <ArkIcon name={tab.icon} size={20} {motionTier} />
          {#if tab.badge && tab.badge() > 0}
            <span class="dock-badge">{tab.badge() > 99 ? "99+" : tab.badge()}</span>
          {/if}
        </span>
        <span class="m-tab-lbl">{tab.label}</span>
      </button>
    {/each}

    <button
      type="button"
      class={["m-tab-btn", (showMobileMore || isMoreKindActive) && "active"]}
      onclick={() => (showMobileMore = !showMobileMore)}
    >
      <span class="m-icon-wrap">
        <ArkIcon name="ui-more-horizontal" size={20} {motionTier} />
      </span>
      <span class="m-tab-lbl">More</span>
    </button>
  </nav>
{:else if pos !== "hidden" && !workspaceStore.zenMode}
  <nav
    class={["nav-dock", `dock-${pos}`, pos === "left" && expandedLeft && "dock-expanded"]}
    aria-label="Primary Navigation"
  >
    <div class="dock-groups">
      {#each NAV_GROUPS as group, gIdx}
        {#if gIdx > 0}
          <span class="group-divider" aria-hidden="true"></span>
        {/if}

        {#if pos === "left" && expandedLeft}
          <span class="group-cap">{group.title}</span>
        {/if}

        <div class="dock-group" role="group" aria-label={group.title}>
          {#each group.items as item}
            <button
              type="button"
              class={[
                "dock-item",
                (activeKind === item.kind ||
                  (item.kind === "library" && activeKind === "reader")) &&
                  "active",
              ]}
              title="{group.title} · {item.label} — {item.hint} (Shift+Click: split)"
              onclick={(e) => handleNavClick(e, item.kind)}
            >
              <ArkIcon name={item.icon} size={19} {motionTier} />
              {#if pos === "top" || (pos === "left" && expandedLeft)}
                <span class="dock-label">{item.label}</span>
              {/if}
              {#if item.badge && item.badge() > 0}
                <span class="dock-badge">{item.badge() > 99 ? "99+" : item.badge()}</span>
              {/if}
            </button>
          {/each}
        </div>
      {/each}
    </div>

    {#if pos === "left"}
      <div class="dock-footer">
        <span class="group-divider" aria-hidden="true"></span>
        <button
          type="button"
          class={["dock-item", activeKind === "console" && "active"]}
          title="System · ARK Console — Command palette & diagnostics (Shift+Click to split)"
          onclick={(e) => handleNavClick(e, "console")}
        >
          <ArkIcon name="tool-cyber" size={18} {motionTier} />
          {#if expandedLeft}
            <span class="dock-label">Console</span>
          {/if}
        </button>
        <button
          type="button"
          class="dock-item"
          title={expandedLeft ? "Collapse Sidebar Labels" : "Expand Sidebar Labels"}
          onclick={toggleExpandedLeft}
        >
          <ArkIcon
            name={expandedLeft ? "ui-chevron-left" : "ui-chevron-right"}
            size={16}
            motionTier="off"
          />
          {#if expandedLeft}
            <span class="dock-label" style="font-size:11.5px;opacity:0.8">Collapse</span>
          {/if}
        </button>
      </div>
    {/if}
  </nav>
{/if}

<style>
  .nav-dock {
    background: var(--ark-bg-elev);
    user-select: none;
    flex-shrink: 0;
    z-index: 20;
  }
  .dock-left {
    width: 52px;
    border-right: 1px solid var(--ark-line);
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 8px 6px;
    transition: width 0.16s ease;
  }
  .dock-left.dock-expanded {
    width: 164px;
    padding: 8px;
  }
  .dock-left .dock-groups,
  .dock-left .dock-group,
  .dock-left .dock-footer {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }
  .dock-left.dock-expanded .dock-groups,
  .dock-left.dock-expanded .dock-group,
  .dock-left.dock-expanded .dock-footer {
    align-items: stretch;
  }
  .group-cap {
    font-size: 9.5px;
    font-weight: 700;
    letter-spacing: 0.09em;
    text-transform: uppercase;
    color: var(--ark-ink-muted);
    padding: 2px 8px 0;
  }
  .dock-left.dock-expanded .group-divider {
    width: 100%;
  }
  .dock-left.dock-expanded .dock-item {
    width: 100%;
    height: 33px;
    justify-content: flex-start;
    padding: 0 10px;
    font-size: 12.5px;
    gap: 9px;
  }
  .dock-label {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .group-divider {
    display: block;
    background: var(--ark-line-strong);
    opacity: 0.65;
  }
  .dock-left .group-divider {
    width: 24px;
    height: 1px;
    margin: 5px 0;
  }
  .dock-top .group-divider,
  .dock-bottom .group-divider {
    width: 1px;
    height: 20px;
    margin: 0 4px;
  }
  .dock-top {
    border-bottom: 1px solid var(--ark-line);
    padding: 4px 10px;
  }
  .dock-top .dock-groups,
  .dock-top .dock-group {
    display: flex;
    align-items: center;
    gap: 4px;
    overflow-x: auto;
  }
  .dock-bottom {
    position: fixed;
    bottom: 12px;
    left: 50%;
    transform: translateX(-50%);
    border: 1px solid var(--ark-line-strong);
    border-radius: calc(var(--ark-radius) + 4px);
    padding: 5px 8px;
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.24);
    background: color-mix(in srgb, var(--ark-bg-card) 92%, transparent);
    backdrop-filter: blur(10px);
  }
  .dock-bottom .dock-groups,
  .dock-bottom .dock-group {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .dock-item {
    position: relative;
    width: 36px;
    height: 36px;
    justify-content: center;
    padding: 0;
    color: var(--ark-ink-muted);
    border-radius: var(--ark-radius-sm);
  }
  .dock-top .dock-item {
    width: auto;
    height: 30px;
    padding: 0 10px;
    font-size: 12px;
  }
  .dock-item:hover {
    color: var(--ark-ink);
    background: color-mix(in srgb, var(--ark-ink) 8%, transparent);
  }
  .dock-item.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
  }
  .dock-badge {
    position: absolute;
    top: 2px;
    right: 2px;
    min-width: 14px;
    height: 14px;
    padding: 0 3px;
    border-radius: 99px;
    background: var(--ark-warn);
    color: #fff;
    font-size: 9.5px;
    font-weight: 700;
    display: grid;
    place-items: center;
  }

  /* Mobile Bottom Navigation Bar & More Modules Sheet */
  .mobile-bottom-bar {
    height: 56px;
    flex-shrink: 0;
    background: var(--ark-bg-elev);
    border-top: 1px solid var(--ark-line);
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    align-items: center;
    padding: 2px 4px;
    user-select: none;
    z-index: 45;
  }
  .m-tab-btn {
    height: 48px;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    padding: 2px;
    border-radius: var(--ark-radius-sm);
    color: var(--ark-ink-muted);
  }
  .m-tab-btn.active {
    color: var(--ark-ink);
    font-weight: 650;
    background: color-mix(in srgb, var(--ark-accent) 13%, transparent);
  }
  .m-icon-wrap {
    position: relative;
    display: grid;
    place-items: center;
    width: 28px;
    height: 24px;
  }
  .m-tab-lbl {
    font-size: 10.5px;
    line-height: 1.1;
    white-space: nowrap;
  }
  .m-sheet-backdrop {
    position: fixed;
    inset: 0;
    bottom: 56px;
    background: rgba(0, 0, 0, 0.36);
    backdrop-filter: blur(2px);
    z-index: 43;
  }
  .m-more-sheet {
    position: fixed;
    left: 8px;
    right: 8px;
    bottom: 64px;
    z-index: 44;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: calc(var(--ark-radius) + 4px);
    padding: 10px 12px 14px;
    box-shadow: 0 -14px 40px rgba(0, 0, 0, 0.32);
    display: grid;
    gap: 10px;
    max-height: calc(100vh - 120px);
    overflow-y: auto;
  }
  .sheet-handle {
    width: 36px;
    height: 4px;
    border-radius: 99px;
    background: var(--ark-line-strong);
    margin: 0 auto;
  }
  .sheet-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 13px;
    padding: 0 2px;
  }
  .sheet-x {
    padding: 4px;
    color: var(--ark-ink-muted);
  }
  .m-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(145px, 1fr));
    gap: 8px;
  }
  .m-card {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 10px 11px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    text-align: left;
  }
  .m-card.active {
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 12%, var(--ark-bg-elev));
  }
  .m-card-txt {
    display: grid;
    gap: 1px;
    min-width: 0;
  }
  .m-card-txt strong {
    font-size: 12.5px;
  }
  .m-card-txt span {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .m-power-strip {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    flex-wrap: wrap;
    padding-top: 8px;
    border-top: 1px solid var(--ark-line);
  }
  .m-power-lbl {
    font-size: 11.5px;
    font-weight: 600;
    color: var(--ark-ink-muted);
  }
  .m-power-btns {
    display: flex;
    gap: 5px;
  }
  .m-pow-btn {
    font-size: 11.5px;
    padding: 5px 9px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
  }
  .m-pow-btn.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
</style>
