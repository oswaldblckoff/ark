<script lang="ts">
  import { BUILTIN_THEMES, themeStore } from "../lib/theme.svelte";
  import type { DockPosition, MotionTier } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    motionTier: MotionTier;
  }

  let { motionTier }: Props = $props();

  let dotfileText = $state("");
  let feedback = $state<string | null>(null);

  function exportDotfile() {
    dotfileText = themeStore.exportDotfileJson();
    void navigator.clipboard.writeText(dotfileText).catch(() => {});
    feedback = "Theme dotfile JSON generated and copied to clipboard.";
  }

  function applyDotfile() {
    if (!dotfileText.trim()) return;
    try {
      themeStore.importDotfileJson(dotfileText);
      feedback = `Applied theme "${themeStore.activePalette.name}".`;
    } catch (err) {
      feedback = `Invalid JSON: ${String(err)}`;
    }
  }
</script>

<div class="settings-page">
  <section class="panel">
    <strong>Visual Profile ("Everyday Editorial" vs "Linux / Operator")</strong>
    <div class="profile-grid">
      <button
        type="button"
        class={["profile-card", themeStore.config.profile === "everyday" && "active"]}
        onclick={() => themeStore.setProfile("everyday")}
      >
        <ArkIcon name="ui-theme-light" size={20} {motionTier} />
        <div>
          <strong>Everyday Editorial</strong>
          <span>Calm 3-zone top bar, comfortable rounded corners (12px), approachable defaults.</span>
        </div>
      </button>

      <button
        type="button"
        class={["profile-card", themeStore.config.profile === "operator" && "active"]}
        onclick={() => themeStore.setProfile("operator")}
      >
        <ArkIcon name="dev-desktop" size={20} {motionTier} />
        <div>
          <strong>Linux / Operator (Tiling WM)</strong>
          <span>Sharp geometry (3px), Waybar workspaces [1..4], live telemetry chip, highlighted active tile border.</span>
        </div>
      </button>
    </div>
  </section>

  <section class="panel">
    <strong>Color Themes</strong>
    <div class="theme-grid">
      {#each BUILTIN_THEMES as th}
        <button
          type="button"
          class={["theme-card", themeStore.config.themeId === th.id && "active"]}
          onclick={() => themeStore.setTheme(th.id)}
        >
          <span class="swatch" style="background:{th.bg};border-color:{th.lineStrong}">
            <span class="swatch-dot" style="background:{th.accent}"></span>
          </span>
          <div>
            <strong>{th.name}</strong>
            <span class="ark-mono">{th.bg} · {th.ink}</span>
          </div>
        </button>
      {/each}
    </div>
  </section>

  <section class="panel">
    <strong>Window, Dock &amp; Tiling Geometry</strong>
    <div class="sliders">
      <label>
        <span>Corner Radius: <b>{themeStore.config.radiusPx}px</b></span>
        <input
          type="range"
          min="0"
          max="18"
          bind:value={themeStore.config.radiusPx}
          oninput={() => themeStore.persistAndApply()}
        />
      </label>
      <label>
        <span>Tile Split Gaps: <b>{themeStore.config.tileGapPx}px</b></span>
        <input
          type="range"
          min="0"
          max="16"
          bind:value={themeStore.config.tileGapPx}
          oninput={() => themeStore.persistAndApply()}
        />
      </label>
      <label>
        <span>Active Tile Border: <b>{themeStore.config.activeBorderPx}px</b></span>
        <input
          type="range"
          min="1"
          max="3"
          bind:value={themeStore.config.activeBorderPx}
          oninput={() => themeStore.persistAndApply()}
        />
      </label>
    </div>

    <div class="row">
      <span>Dock Position:</span>
      {#each ["left", "top", "bottom", "hidden"] as pos}
        <button
          type="button"
          class={["ark-btn", themeStore.config.dockPosition === pos && "active-pill"]}
          onclick={() => themeStore.setDockPosition(pos as DockPosition)}
        >
          {pos}
        </button>
      {/each}
    </div>

    <div class="checks">
      <label class="chk">
        <input
          type="checkbox"
          bind:checked={themeStore.config.topBar.workspaces}
          onchange={() => themeStore.persistAndApply()}
        />
        Waybar Workspaces [1..4]
      </label>
      <label class="chk">
        <input
          type="checkbox"
          bind:checked={themeStore.config.topBar.telemetry}
          onchange={() => themeStore.persistAndApply()}
        />
        Inline Disk/RAM Telemetry
      </label>
      <label class="chk">
        <input
          type="checkbox"
          bind:checked={themeStore.config.autoRestoreSession}
          onchange={() => themeStore.persistAndApply()}
        />
        Auto-restore previous tiling session on startup
      </label>
      <label class="chk">
        <input
          type="checkbox"
          checked={themeStore.config.nativeWindowFrame}
          onchange={(e) => void themeStore.setNativeWindowFrame((e.currentTarget as HTMLInputElement).checked)}
        />
        Use native OS window titlebar
      </label>
    </div>
  </section>

  <section class="panel">
    <div style="display:flex;justify-content:space-between;align-items:center;flex-wrap:wrap;gap:8px">
      <strong>Theme &amp; Layout Dotfile (Export / Import JSON)</strong>
      <div style="display:flex;gap:6px">
        <button type="button" class="ark-btn" onclick={exportDotfile}>
          <ArkIcon name="act-export" size={14} {motionTier} />
          Export Current JSON
        </button>
        <button type="button" class="ark-btn-primary" onclick={applyDotfile}>
          <ArkIcon name="act-import" size={14} {motionTier} />
          Apply JSON
        </button>
        <button type="button" class="ark-btn" onclick={() => themeStore.resetDefaults()}>
          Reset Defaults
        </button>
      </div>
    </div>
    <textarea
      bind:value={dotfileText}
      rows="5"
      class="ark-mono"
      placeholder="Click 'Export Current JSON' to inspect/share your theme & geometry dotfile, or paste custom JSON here…"
    ></textarea>
    {#if feedback}
      <small style="color:var(--ark-ink-muted)">{feedback}</small>
    {/if}
  </section>

  <section class="panel disclaimer">
    <strong>About ARK &amp; Informational Notice</strong>
    <p>
      ARK is an independent open-format knowledge engine and is not affiliated with Wikimedia Foundation, OpenZIM, Kiwix, OpenStreetMap, or Protomaps. Imported packages retain their respective publisher licenses. All medical, survival, and engineering reference materials are provided strictly <b>"AS IS"</b> for informational purposes only and do not constitute professional medical or emergency advice.
    </p>
  </section>
</div>

<style>
  .settings-page {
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
    gap: 11px;
  }
  .profile-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: 10px;
  }
  .profile-card,
  .theme-card {
    text-align: left;
    padding: 11px 13px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    align-items: flex-start;
    gap: 10px;
  }
  .profile-card.active,
  .theme-card.active,
  .active-pill {
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 12%, var(--ark-bg-card));
  }
  .profile-card div,
  .theme-card div {
    display: grid;
    gap: 2px;
  }
  .profile-card span,
  .theme-card span {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .theme-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(190px, 1fr));
    gap: 8px;
  }
  .swatch {
    width: 28px;
    height: 28px;
    border-radius: 7px;
    border: 1px solid;
    display: grid;
    place-items: center;
    flex-shrink: 0;
  }
  .swatch-dot {
    width: 10px;
    height: 10px;
    border-radius: 50%;
  }
  .sliders {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: 12px;
  }
  .sliders label {
    display: grid;
    gap: 4px;
    font-size: 12px;
  }
  .row,
  .checks {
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
  .disclaimer p {
    margin: 0;
    font-size: 12px;
    color: var(--ark-ink-muted);
    line-height: 1.55;
  }
</style>
