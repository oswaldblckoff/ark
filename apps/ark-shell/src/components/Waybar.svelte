<script lang="ts">
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { audioStore } from "../lib/audio.svelte";
  import { timerStore } from "../lib/timer.svelte";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    EngineSnapshot,
    HardwareTelemetry,
    IndexProgress,
    MotionTier,
    ResourceMode,
  } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";

  interface Props {
    snapshot: EngineSnapshot | null;
    hardware: HardwareTelemetry | null;
    bgIndexProgress?: IndexProgress | null;
    bgIndexPaused?: boolean;
    motionTier: MotionTier;
    onOpenOmnibar: () => void;
    onOpenQuickCapture?: () => void;
    onChangeResourceMode: (mode: ResourceMode) => void;
    onToggleBgIndexPause?: () => void;
  }

  let {
    snapshot,
    hardware,
    bgIndexProgress = null,
    bgIndexPaused = false,
    motionTier,
    onOpenOmnibar,
    onOpenQuickCapture,
    onChangeResourceMode,
    onToggleBgIndexPause,
  }: Props = $props();

  let showResourcePopover = $state(false);
  let statusWrapEl = $state<HTMLDivElement | null>(null);

  $effect(() => {
    if (!showResourcePopover) return;
    const onDocDown = (e: MouseEvent) => {
      if (statusWrapEl && !statusWrapEl.contains(e.target as Node)) {
        showResourcePopover = false;
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") showResourcePopover = false;
    };
    document.addEventListener("mousedown", onDocDown);
    window.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocDown);
      window.removeEventListener("keydown", onKey);
    };
  });

  const showWorkspaces = $derived(
    !themeStore.isMobile &&
      (themeStore.config.profile === "operator" ||
        themeStore.config.topBar.workspaces ||
        workspaceStore.hasMultipleWorkspacesInUse),
  );
  const showInlineTelemetry = $derived(
    !themeStore.isMobile &&
      (themeStore.config.profile === "operator" || themeStore.config.topBar.telemetry),
  );

  const canGoBack = $derived(
    workspaceStore.activeTab?.kind === "reader" && workspaceStore.activeTab.historyIndex > 0,
  );
  const canGoForward = $derived(
    workspaceStore.activeTab?.kind === "reader" &&
      workspaceStore.activeTab.historyIndex < workspaceStore.activeTab.history.length - 1,
  );

  const omnibarBadge = $derived(
    themeStore.config.shortcuts.omnibar.replace(/\+/g, " "),
  );

  function fmtMem(bytes: number): string {
    if (bytes >= 1024 ** 3) return `${(bytes / 1024 ** 3).toFixed(1)}G`;
    return `${Math.round(bytes / 1024 ** 2)}M`;
  }

  async function minWin() {
    try {
      await getCurrentWindow().minimize();
    } catch {}
  }

  async function maxWin() {
    try {
      await getCurrentWindow().toggleMaximize();
    } catch {}
  }

  async function closeWin() {
    try {
      await getCurrentWindow().close();
    } catch {}
  }

  function startDrag(e: MouseEvent) {
    if (themeStore.config.nativeWindowFrame) return;
    const target = e.target as HTMLElement | null;
    if (target?.closest("button, input, select, a, .popover")) return;
    if (e.detail === 2) {
      void maxWin();
      return;
    }
    getCurrentWindow().startDragging().catch(() => {});
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<header class={["waybar", themeStore.isMobile && "waybar-mobile"]} onmousedown={startDrag}>
  {#if themeStore.isMobile}
    <div class="m-left">
      <button
        type="button"
        class="brand-btn"
        title="ARK Bridge (Home)"
        onclick={() => workspaceStore.openView("bridge")}
      >
        <span class="brand-badge">
          <ArkIcon name="logo-mark" size={15} {motionTier} />
        </span>
      </button>

      {#if canGoBack}
        <button
          type="button"
          class="m-icon-btn"
          title="Back"
          onclick={() => workspaceStore.navigateHistory(-1)}
        >
          <ArkIcon name="ui-chevron-left" size={16} {motionTier} />
        </button>
      {/if}

      <span class="m-title">
        {workspaceStore.activeTab?.title ?? "ARK"}
      </span>
    </div>

    <div class="m-right">
      {#if audioStore.currentTrack}
        <button
          type="button"
          class="m-icon-btn"
          title={audioStore.playing ? "Pause audio" : "Play audio"}
          onclick={() => audioStore.togglePlay()}
        >
          <ArkIcon name={audioStore.playing ? "act-pause" : "act-play"} size={15} motionTier="off" />
        </button>
      {/if}

      {#if timerStore.hasActiveIndicator}
        <button
          type="button"
          class="waybar-timer-pill ark-mono"
          onclick={() =>
            workspaceStore.openView("toolbox", {
              miniTool: "timer",
              title: "Focus Timer & Stopwatch",
              icon: "status-indexing",
            })}
        >
          {timerStore.formattedTime}
        </button>
      {/if}

      {#if onOpenQuickCapture}
        <button
          type="button"
          class="m-icon-btn"
          title="Quick Capture ({themeStore.config.shortcuts.quickCapture})"
          onclick={onOpenQuickCapture}
        >
          <ArkIcon name="ui-plus" size={16} {motionTier} />
        </button>
      {/if}

      <button
        type="button"
        class="m-icon-btn"
        title="Search & Commands ({themeStore.config.shortcuts.omnibar})"
        onclick={onOpenOmnibar}
      >
        <ArkIcon name="act-search" size={16} {motionTier} />
      </button>

      <button
        type="button"
        class="m-icon-btn"
        title="Switch Light / Dark Theme"
        onclick={() => themeStore.toggleLightDark()}
      >
        <ArkIcon
          name={themeStore.activePalette.isDark ? "ui-theme-light" : "ui-theme-dark"}
          size={16}
          {motionTier}
        />
      </button>

      {#if !themeStore.config.nativeWindowFrame}
        <div class="win-controls compact">
          <button type="button" class="win-btn" title="Minimize" onclick={minWin}>
            <ArkIcon name="ui-minus" size={13} motionTier="off" />
          </button>
          <button
            type="button"
            class="win-btn win-close"
            title={themeStore.config.closeToTray ? "Hide to System Tray" : "Close"}
            onclick={closeWin}
          >
            <ArkIcon name="ui-close" size={13} motionTier="off" />
          </button>
        </div>
      {/if}
    </div>
  {:else}
    <div class="waybar-left">
      <button
        type="button"
        class="brand-btn"
        title="ARK Bridge (Home)"
        onclick={() => workspaceStore.openView("bridge")}
      >
        <span class="brand-badge">
          <ArkIcon name="logo-mark" size={16} {motionTier} />
        </span>
        <span class="brand-label">ARK</span>
      </button>

      {#if showWorkspaces}
        <div class="ws-pills" role="tablist" aria-label="Virtual Workspaces">
          {#each workspaceStore.desktops as ws}
            <button
              type="button"
              class={["ws-pill", workspaceStore.activeWorkspaceIndex === ws.index && "active"]}
              title="Workspace {ws.label} (Alt+{ws.label})"
              onclick={() => workspaceStore.switchWorkspace(ws.index)}
            >
              {ws.label}
            </button>
          {/each}
        </div>
      {/if}

      <div class="nav-history">
        <button
          type="button"
          disabled={!canGoBack}
          title="Back"
          onclick={() => workspaceStore.navigateHistory(-1)}
        >
          <ArkIcon name="ui-chevron-left" size={15} {motionTier} />
        </button>
        <button
          type="button"
          disabled={!canGoForward}
          title="Forward"
          onclick={() => workspaceStore.navigateHistory(1)}
        >
          <ArkIcon name="ui-chevron-right" size={15} {motionTier} />
        </button>
      </div>

      {#if workspaceStore.activeTab}
        <span class="crumb-title">{workspaceStore.activeTab.title}</span>
      {/if}
    </div>

    <div class="waybar-center">
      <button type="button" class="omnibar-trigger" onclick={onOpenOmnibar}>
        <ArkIcon name="act-search" size={14} {motionTier} />
        <span class="omnibar-placeholder">Search knowledge, calculate, or run :commands…</span>
        <kbd>{omnibarBadge}</kbd>
      </button>
    </div>

    <div class="waybar-right">
      {#if audioStore.currentTrack}
        <div class="waybar-media-pill" title="Background Audio Player">
          <button
            type="button"
            class="mp-title"
            onclick={() =>
              workspaceStore.openView("toolbox", {
                miniTool: "player",
                title: "Audio & Music Player",
                icon: "act-play",
              })}
          >
            ♪ {audioStore.currentTrack.title}
          </button>
          <button type="button" class="mp-btn" title="Previous" onclick={() => audioStore.prev()}>
            ‹
          </button>
          <button
            type="button"
            class="mp-btn"
            title={audioStore.playing ? "Pause" : "Play"}
            onclick={() => audioStore.togglePlay()}
          >
            {audioStore.playing ? "❚❚" : "▶"}
          </button>
          <button type="button" class="mp-btn" title="Next" onclick={() => audioStore.next(false)}>
            ›
          </button>
        </div>
      {/if}

      {#if timerStore.hasActiveIndicator}
        <button
          type="button"
          class={["waybar-timer-pill ark-mono", timerStore.running && "is-ticking"]}
          title="Open Focus Timer & Stopwatch"
          onclick={() =>
            workspaceStore.openView("toolbox", {
              miniTool: "timer",
              title: "Focus Timer & Stopwatch",
              icon: "status-indexing",
            })}
        >
          ⏱ {timerStore.formattedTime}
        </button>
      {/if}

      {#if showInlineTelemetry && snapshot}
        <span class="telemetry-chip ark-mono" title="Active Storage & RAM Budget">
          <ArkIcon name="res-disk" size={13} {motionTier} />
          {fmtMem(snapshot.budget_report.storage.used_bytes)}
          <span class="sep">·</span>
          <ArkIcon name="res-ram" size={13} {motionTier} />
          {fmtMem(hardware?.available_ram_bytes ?? snapshot.budget_report.ram.limit_bytes)}
        </span>
      {/if}

      {#if onOpenQuickCapture}
        <button
          type="button"
          class="icon-pill"
          title="Quick Capture Thought ({themeStore.config.shortcuts.quickCapture})"
          onclick={onOpenQuickCapture}
        >
          <ArkIcon name="ui-plus" size={15} {motionTier} />
        </button>
      {/if}

      {#if themeStore.config.topBar.splitControls}
        <button
          type="button"
          class="icon-pill"
          title="Split Tile Right ({themeStore.config.shortcuts.splitRight})"
          onclick={() => workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, "row")}
        >
          <ArkIcon name="ui-sidebar" size={15} {motionTier} />
        </button>
        <button
          type="button"
          class={["icon-pill", workspaceStore.zenMode && "active-pill"]}
          title="Toggle Zen Mode ({themeStore.config.shortcuts.zenMode})"
          onclick={() => (workspaceStore.zenMode = !workspaceStore.zenMode)}
        >
          <ArkIcon name="ui-fullscreen" size={15} {motionTier} />
        </button>
      {/if}

      <button
        type="button"
        class="icon-pill"
        title="Switch Light / Dark Theme ({themeStore.config.shortcuts.toggleTheme})"
        onclick={() => themeStore.toggleLightDark()}
      >
        <ArkIcon
          name={themeStore.activePalette.isDark ? "ui-theme-light" : "ui-theme-dark"}
          size={15}
          {motionTier}
        />
      </button>

      {#if themeStore.config.topBar.networkStatus}
        <div bind:this={statusWrapEl} class="status-wrap">
          <button
            type="button"
            class="status-pill"
            onclick={() => (showResourcePopover = !showResourcePopover)}
            title="Offline Governor & Resource Budget Bar"
          >
            <span class={["status-dot", snapshot?.porter_lan_active && "porter-live"]}></span>
            <span class="status-text">
              {#if snapshot?.porter_lan_active}
                Porter Wi-Fi
              {:else if bgIndexProgress}
                {bgIndexPaused ? "Paused" : "Indexing"} {Math.min(99, Math.round((bgIndexProgress.next_resume_offset / Math.max(1, bgIndexProgress.total_entries)) * 100))}%
              {:else}
                {snapshot?.resource_mode ?? "balanced"}
              {/if}
            </span>
          </button>

          {#if showResourcePopover && snapshot}
            <div class="popover">
              <div class="pop-head">
                <strong>Resource Governor</strong>
                <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
                  Motion: {snapshot.motion_tier}
                </span>
              </div>

              <div class="mode-row">
                {#each [
                  { id: "eco", label: "Eco", icon: "mode-eco" },
                  { id: "balanced", label: "Balanced", icon: "mode-balanced" },
                  { id: "performance", label: "Perf", icon: "mode-performance" },
                ] as m}
                  <button
                    type="button"
                    class={["mode-btn", snapshot.resource_mode === m.id && "selected"]}
                    onclick={() => onChangeResourceMode(m.id as ResourceMode)}
                  >
                    <ArkIcon name={m.icon} size={14} {motionTier} />
                    {m.label}
                  </button>
                {/each}
              </div>

              <div class="meter-block">
                <div class="meter-label">
                  <span>Persistent Storage</span>
                  <span class="ark-mono">
                    {fmtMem(snapshot.budget_report.storage.used_bytes)} / {fmtMem(snapshot.budget_report.storage.limit_bytes)}
                  </span>
                </div>
                <div class="meter-track">
                  <div
                    class="meter-fill"
                    style="width: {Math.min(100, snapshot.budget_report.storage.utilization_permille / 10)}%"
                  ></div>
                </div>
              </div>

              <div class="meter-block">
                <div class="meter-label">
                  <span>Module RAM Ceiling</span>
                  <span class="ark-mono">
                    {fmtMem(snapshot.budget_report.ram.used_bytes)} / {fmtMem(snapshot.budget_report.ram.limit_bytes)}
                  </span>
                </div>
                <div class="meter-track">
                  <div
                    class="meter-fill"
                    style="width: {Math.min(100, snapshot.budget_report.ram.utilization_permille / 10)}%"
                  ></div>
                </div>
              </div>

              {#if bgIndexProgress && onToggleBgIndexPause}
                <div class="meter-block" style="display:flex;align-items:center;justify-content:space-between;gap:8px;padding-top:2px">
                  <span style="font-size:11.5px;color:var(--ark-ink-muted)">
                    {bgIndexPaused ? "Indexing paused" : "Background indexing"} · {bgIndexProgress.indexed_doc_count} docs
                  </span>
                  <button
                    type="button"
                    class="ark-btn"
                    style="padding:3px 9px;font-size:11.5px"
                    onclick={onToggleBgIndexPause}
                  >
                    {bgIndexPaused ? "Resume" : "Pause"}
                  </button>
                </div>
              {/if}

              <div class="pop-foot">
                <span>{snapshot.catalog_document_count} indexed docs · {snapshot.installed_package_count} packs</span>
                <button
                  type="button"
                  class="ark-btn"
                  style="padding:3px 8px;font-size:11.5px"
                  onclick={() => {
                    showResourcePopover = false;
                    workspaceStore.openView("packages");
                  }}
                >
                  Configure
                </button>
              </div>
            </div>
          {/if}
        </div>
      {/if}

      {#if !themeStore.config.nativeWindowFrame}
        <div class="win-controls">
          <button type="button" class="win-btn" title="Minimize" onclick={minWin}>
            <ArkIcon name="ui-minus" size={14} motionTier="off" />
          </button>
          <button type="button" class="win-btn" title="Maximize" onclick={maxWin}>
            <span class="max-box"></span>
          </button>
          <button
            type="button"
            class="win-btn win-close"
            title={themeStore.config.closeToTray ? "Hide to System Tray" : "Close"}
            onclick={closeWin}
          >
            <ArkIcon name="ui-close" size={14} motionTier="off" />
          </button>
        </div>
      {/if}
    </div>
  {/if}
</header>

<style>
  .waybar {
    height: 38px;
    background: var(--ark-bg-elev);
    border-bottom: 1px solid var(--ark-line);
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    align-items: center;
    padding: 0 8px;
    gap: 10px;
    user-select: none;
    flex-shrink: 0;
    z-index: 30;
  }
  .waybar.waybar-mobile {
    height: 42px;
    display: flex;
    justify-content: space-between;
    padding: 0 6px;
    gap: 6px;
  }
  .m-left,
  .m-right {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
  }
  .m-left {
    flex: 1;
  }
  .m-title {
    font-size: 13.5px;
    font-weight: 650;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .m-icon-btn {
    width: 34px;
    height: 34px;
    padding: 0;
    justify-content: center;
    color: var(--ark-ink-muted);
    flex-shrink: 0;
  }
  .m-icon-btn:hover {
    color: var(--ark-ink);
  }
  .waybar-left,
  .waybar-right {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
  }
  .waybar-right {
    justify-content: flex-end;
  }
  .brand-btn {
    padding: 3px 8px 3px 4px;
    font-weight: 700;
    letter-spacing: 0.06em;
    font-size: 12.5px;
  }
  .waybar-mobile .brand-btn {
    padding: 4px;
  }
  .brand-badge {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    display: grid;
    place-items: center;
  }
  .ws-pills {
    display: flex;
    gap: 3px;
    padding: 2px;
    background: var(--ark-bg);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .ws-pill {
    padding: 2px 8px;
    font-family: var(--ark-mono);
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    border-radius: calc(var(--ark-radius-sm) - 2px);
  }
  .ws-pill.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 650;
  }
  .nav-history {
    display: flex;
    gap: 2px;
  }
  .nav-history button:disabled {
    opacity: 0.32;
    pointer-events: none;
  }
  .crumb-title {
    font-size: 12.5px;
    color: var(--ark-ink-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 200px;
  }
  .omnibar-trigger {
    width: clamp(220px, 32vw, 440px);
    justify-content: space-between;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    padding: 4px 9px 4px 10px;
    color: var(--ark-ink-muted);
    font-size: 12.5px;
  }
  .omnibar-trigger:hover {
    border-color: var(--ark-line-strong);
    color: var(--ark-ink);
  }
  .omnibar-placeholder {
    flex: 1;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  kbd {
    font-family: var(--ark-mono);
    font-size: 10.5px;
    padding: 1px 5px;
    border-radius: 4px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    color: var(--ark-ink-muted);
  }
  .telemetry-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 11.5px;
    padding: 3px 8px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    border-radius: var(--ark-radius-sm);
    color: var(--ark-ink-muted);
  }
  .sep {
    opacity: 0.5;
  }
  .icon-pill {
    padding: 5px;
    color: var(--ark-ink-muted);
  }
  .icon-pill:hover,
  .active-pill {
    color: var(--ark-ink);
    background: color-mix(in srgb, var(--ark-ink) 9%, transparent);
  }
  .status-wrap {
    position: relative;
  }
  .status-pill {
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    padding: 3px 9px;
    font-size: 11.5px;
    text-transform: capitalize;
  }
  .status-dot {
    width: 7px;
    height: 7px;
    border-radius: 50%;
    background: var(--ark-ok);
  }
  .status-dot.porter-live {
    background: var(--ark-warn);
    box-shadow: 0 0 0 3px color-mix(in srgb, var(--ark-warn) 25%, transparent);
  }
  .popover {
    position: absolute;
    top: calc(100% + 6px);
    right: 0;
    width: min(290px, calc(100vw - 20px));
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    padding: 13px;
    box-shadow: 0 18px 46px rgba(0, 0, 0, 0.28);
    display: grid;
    gap: 11px;
    z-index: 60;
  }
  .pop-head,
  .pop-foot,
  .meter-label {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .pop-foot {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    border-top: 1px solid var(--ark-line);
    padding-top: 9px;
  }
  .mode-row {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 5px;
  }
  .mode-btn {
    justify-content: center;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    font-size: 12px;
    padding: 5px 6px;
  }
  .mode-btn.selected {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
  .meter-block {
    display: grid;
    gap: 4px;
    font-size: 11.5px;
  }
  .meter-track {
    height: 7px;
    background: var(--ark-bg);
    border: 1px solid var(--ark-line);
    border-radius: 99px;
    overflow: hidden;
  }
  .meter-fill {
    height: 100%;
    background: var(--ark-accent);
  }
  .win-controls {
    display: flex;
    align-items: center;
    margin-left: 2px;
  }
  .win-controls.compact .win-btn {
    width: 26px;
    height: 28px;
  }
  .win-btn {
    width: 30px;
    height: 28px;
    justify-content: center;
    padding: 0;
    color: var(--ark-ink-muted);
  }
  .win-btn:hover {
    color: var(--ark-ink);
  }
  .win-close:hover {
    background: var(--ark-danger);
    color: #fff;
  }
  .max-box {
    width: 10px;
    height: 10px;
    border: 1.5px solid currentColor;
    border-radius: 2px;
  }
  .waybar-media-pill {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    padding: 2px 5px 2px 8px;
    border-radius: 99px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    font-size: 11.5px;
    max-width: 210px;
  }
  .mp-title {
    max-width: 120px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-weight: 600;
    color: var(--ark-ink);
    padding: 1px 4px;
  }
  .mp-btn {
    padding: 1px 4px;
    font-size: 11px;
    color: var(--ark-ink-muted);
    border-radius: 4px;
  }
  .mp-btn:hover {
    color: var(--ark-accent);
  }
  .waybar-timer-pill {
    padding: 3px 8px;
    border-radius: 99px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    font-size: 11px;
    font-weight: 700;
    color: var(--ark-ink-muted);
  }
  .waybar-timer-pill.is-ticking {
    border-color: var(--ark-accent);
    color: var(--ark-accent);
  }
  @media (max-width: 920px) {
    .crumb-title,
    .telemetry-chip,
    .waybar-media-pill .mp-title {
      display: none;
    }
    .omnibar-trigger {
      width: 200px;
    }
  }
</style>
