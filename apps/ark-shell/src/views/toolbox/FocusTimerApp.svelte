<script lang="ts">
  import { timerStore } from "../../lib/timer.svelte";

  const PRESETS = [
    { minutes: 25, label: "25m Focus" },
    { minutes: 50, label: "50m Deep" },
    { minutes: 5, label: "5m Break" },
    { minutes: 15, label: "15m Rest" },
  ];

  let customMinutes = $state(30);

  function applyCustom() {
    if (Number.isFinite(customMinutes) && customMinutes >= 1) {
      timerStore.setPreset(customMinutes);
    }
  }
</script>

<div class="timer-shell">
  <section class="timer-card">
    <div class="mode-switch" role="tablist" aria-label="Timer mode">
      <button
        type="button"
        class={[timerStore.mode === "focus" && "active"]}
        onclick={() => timerStore.setMode("focus")}
      >
        Focus Timer
      </button>
      <button
        type="button"
        class={[timerStore.mode === "stopwatch" && "active"]}
        onclick={() => timerStore.setMode("stopwatch")}
      >
        Stopwatch
      </button>
    </div>

    <div class="clock-face">
      <div class="clock-digits ark-mono">{timerStore.formattedTime}</div>
      {#if timerStore.mode === "focus"}
        <div class="progress-track">
          <div class="progress-fill" style="width: {timerStore.progressRatio * 100}%;"></div>
        </div>
        <div class="clock-sub">
          {timerStore.presetMinutes} min session · {timerStore.completedSessions} completed
        </div>
      {:else}
        <div class="clock-sub">{timerStore.laps.length} lap(s) recorded</div>
      {/if}
    </div>

    <div class="btn-row">
      <button
        type="button"
        class="ark-btn-primary big-btn"
        onclick={() => timerStore.toggleRun()}
      >
        {timerStore.running ? "Pause" : "Start"}
      </button>
      {#if timerStore.mode === "stopwatch"}
        <button
          type="button"
          class="ark-btn big-btn"
          disabled={timerStore.elapsedMs === 0}
          onclick={() => timerStore.addLap()}
        >
          Lap
        </button>
      {/if}
      <button
        type="button"
        class="ark-btn big-btn"
        onclick={() => timerStore.reset()}
      >
        Reset
      </button>
    </div>

    {#if timerStore.mode === "focus"}
      <div class="preset-row">
        {#each PRESETS as p}
          <button
            type="button"
            class={["preset-pill", timerStore.presetMinutes === p.minutes && "active"]}
            onclick={() => timerStore.setPreset(p.minutes)}
          >
            {p.label}
          </button>
        {/each}
      </div>

      <div class="custom-row">
        <label for="ark-timer-custom">Custom (min)</label>
        <input
          id="ark-timer-custom"
          type="number"
          min="1"
          max="180"
          bind:value={customMinutes}
        />
        <button type="button" class="ark-btn" onclick={applyCustom}>Set</button>
      </div>

      <label class="chime-toggle">
        <input type="checkbox" bind:checked={timerStore.soundEnabled} />
        <span>Play gentle WebAudio chime when finished</span>
      </label>
    {:else if timerStore.laps.length > 0}
      <div class="laps-list">
        {#each timerStore.laps as lap (lap.index)}
          <div class="lap-row ark-mono">
            <span>Lap #{lap.index}</span>
            <span>+{timerStore.formatMs(lap.deltaMs)}</span>
            <strong>{timerStore.formatMs(lap.elapsedMs)}</strong>
          </div>
        {/each}
      </div>
    {/if}
  </section>
</div>

<style>
  .timer-shell {
    height: 100%;
    padding: 16px;
    display: grid;
    place-items: start center;
    overflow: auto;
  }
  .timer-card {
    width: min(440px, 100%);
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 18px;
    display: grid;
    gap: 16px;
  }
  .mode-switch {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 6px;
    padding: 4px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
  }
  .mode-switch button {
    min-height: 36px;
    border-radius: calc(var(--ark-radius-sm) - 2px);
    font-weight: 600;
    font-size: 13px;
    color: var(--ark-ink-muted);
  }
  .mode-switch button.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
  }
  .clock-face {
    display: grid;
    gap: 10px;
    text-align: center;
    padding: 12px 0;
  }
  .clock-digits {
    font-size: clamp(42px, 11vw, 64px);
    font-weight: 700;
    line-height: 1;
    letter-spacing: -0.02em;
    font-variant-numeric: tabular-nums;
  }
  .progress-track {
    height: 6px;
    border-radius: 99px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    overflow: hidden;
  }
  .progress-fill {
    height: 100%;
    background: var(--ark-accent);
    transition: width 0.25s linear;
  }
  .clock-sub {
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .btn-row {
    display: flex;
    gap: 8px;
    justify-content: center;
    flex-wrap: wrap;
  }
  .big-btn {
    min-height: 44px;
    min-width: 96px;
    justify-content: center;
    font-size: 13.5px;
    font-weight: 650;
  }
  .preset-row {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 6px;
  }
  @media (max-width: 460px) {
    .preset-row {
      grid-template-columns: repeat(2, 1fr);
    }
  }
  .preset-pill {
    min-height: 36px;
    font-size: 12px;
    font-weight: 600;
    border-radius: var(--ark-radius-sm);
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    color: var(--ark-ink-muted);
  }
  .preset-pill.active {
    border-color: var(--ark-accent);
    color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 12%, var(--ark-bg-elev));
  }
  .custom-row {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12.5px;
  }
  .custom-row input {
    width: 82px;
  }
  .chime-toggle {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .laps-list {
    max-height: 180px;
    overflow-y: auto;
    display: grid;
    gap: 4px;
  }
  .lap-row {
    display: flex;
    justify-content: space-between;
    padding: 6px 10px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-elev);
    font-size: 12px;
  }
</style>
