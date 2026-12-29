<script lang="ts">
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { MotionTier, ViewKind } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";

  interface Props {
    motionTier: MotionTier;
    dueCardCount: number;
  }

  let { motionTier, dueCardCount }: Props = $props();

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

  const activeKind = $derived(workspaceStore.activeTab?.kind ?? "bridge");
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
    if (e.shiftKey) {
      workspaceStore.openView(kind, { inSplit: "row" });
    } else if (e.ctrlKey || e.metaKey || e.button === 1) {
      workspaceStore.openView(kind, { inNewTab: true });
    } else {
      workspaceStore.openView(kind);
    }
  }
</script>

{#if pos !== "hidden" && !workspaceStore.zenMode}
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
    top: 3px;
    right: 3px;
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
</style>
