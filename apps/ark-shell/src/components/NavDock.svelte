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

  const NAV_ITEMS: { kind: ViewKind; label: string; icon: string; badge?: () => number }[] = [
    { kind: "library", label: "Library", icon: "nav-library" },
    { kind: "atlas", label: "Atlas & Maps", icon: "nav-atlas" },
    { kind: "vault", label: "Vault & Clipper", icon: "nav-vault" },
    { kind: "learn", label: "ARK Learn", icon: "nav-learn", badge: () => dueCardCount },
    { kind: "toolbox", label: "Toolbox", icon: "nav-toolbox" },
    { kind: "packages", label: "Packages", icon: "nav-packages" },
    { kind: "porter", label: "ARK Porter", icon: "nav-porter" },
    { kind: "settings", label: "Settings", icon: "nav-settings" },
  ];

  const activeKind = $derived(workspaceStore.activeTab?.kind ?? "bridge");
  const pos = $derived(themeStore.config.dockPosition);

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
  <nav class="nav-dock dock-{pos}" aria-label="Primary Navigation">
    <div class="dock-list">
      {#each NAV_ITEMS as item}
        <button
          type="button"
          class={[
            "dock-item",
            (activeKind === item.kind || (item.kind === "library" && activeKind === "reader")) && "active",
          ]}
          title="{item.label} (Click: open · Ctrl+Click: new tab · Shift+Click: split tile)"
          onclick={(e) => handleNavClick(e, item.kind)}
        >
          <ArkIcon name={item.icon} size={20} {motionTier} />
          {#if pos === "top"}
            <span class="dock-label">{item.label}</span>
          {/if}
          {#if item.badge && item.badge() > 0}
            <span class="dock-badge">{item.badge() > 99 ? "99+" : item.badge()}</span>
          {/if}
        </button>
      {/each}
    </div>

    {#if pos === "left"}
      <div class="dock-footer">
        <button
          type="button"
          class={["dock-item", activeKind === "console" && "active"]}
          title="ARK TUI Console (Shift+Click to split)"
          onclick={(e) => handleNavClick(e, "console")}
        >
          <ArkIcon name="tool-cyber" size={18} {motionTier} />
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
    width: 50px;
    border-right: 1px solid var(--ark-line);
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    padding: 8px 6px;
  }
  .dock-left .dock-list,
  .dock-left .dock-footer {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
  }
  .dock-top {
    border-bottom: 1px solid var(--ark-line);
    padding: 4px 10px;
  }
  .dock-top .dock-list {
    display: flex;
    align-items: center;
    gap: 6px;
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
  .dock-bottom .dock-list {
    display: flex;
    align-items: center;
    gap: 6px;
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
    font-size: 12.5px;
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
