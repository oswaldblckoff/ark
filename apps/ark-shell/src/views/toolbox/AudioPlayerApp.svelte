<script lang="ts">
  import { onMount } from "svelte";
  import { audioStore } from "../../lib/audio.svelte";
  import { pickDirectory, pickOpenFile } from "../../lib/dialogs";
  import type { MotionTier, PlayerSkinId } from "../../lib/types";
  import ArkIcon from "../../components/ArkIcon.svelte";

  interface Props {
    isFloating?: boolean;
    motionTier: MotionTier;
  }

  let { isFloating = false, motionTier }: Props = $props();

  const SKINS: { id: PlayerSkinId; label: string }[] = [
    { id: "minimal", label: "Minimal" },
    { id: "vinyl", label: "Vinyl" },
    { id: "terminal", label: "TUI" },
  ];

  function fmtTime(sec: number): string {
    if (!Number.isFinite(sec) || sec < 0) return "0:00";
    const whole = Math.floor(sec);
    const hrs = Math.floor(whole / 3600);
    const mins = Math.floor((whole % 3600) / 60);
    const s = whole % 60;
    const pad = (n: number) => String(n).padStart(2, "0");
    return hrs > 0 ? `${hrs}:${pad(mins)}:${pad(s)}` : `${mins}:${pad(s)}`;
  }

  function fmtSize(bytes: number): string {
    if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }

  function tuiBar(ratio: number, width = 22): string {
    const filled = Math.round(Math.min(1, Math.max(0, ratio)) * width);
    return `[${"█".repeat(filled)}${"░".repeat(Math.max(0, width - filled))}]`;
  }

  async function handleAddFolder() {
    const picked = await pickDirectory("Add External Music / Audio Folder");
    if (picked) {
      await audioStore.addFolder(picked);
    }
  }

  async function handleImportTrack() {
    const picked = await pickOpenFile(
      "Import Audio Track into ARK Library",
      "Audio Files",
      ["flac", "mp3", "ogg", "opus", "wav", "m4a", "aac", "webm"],
    );
    if (picked) {
      await audioStore.importFile(picked);
    }
  }

  const currentTrack = $derived(audioStore.currentTrack);
  const tracks = $derived(audioStore.filteredTracks);
  const folders = $derived(audioStore.library?.folders ?? []);
  const skin = $derived(audioStore.skin);
  const progressPct = $derived(audioStore.progressRatio * 100);
  const spinAllowed = $derived(skin === "vinyl" && audioStore.playing && motionTier !== "off");

  onMount(() => {
    if (!audioStore.library) {
      void audioStore.refreshLibrary();
    }
  });
</script>

<div
  class={[
    "player-shell",
    isFloating && "is-floating",
    `skin-${skin}`,
  ]}
>
  <section class="deck-card">
    <div class="deck-top-row">
      <div class="skin-tabs" role="tablist" aria-label="Player built-in style">
        {#each SKINS as s}
          <button
            type="button"
            class={["skin-pill", skin === s.id && "active"]}
            onclick={() => audioStore.setSkin(s.id)}
          >
            {s.label}
          </button>
        {/each}
      </div>

      <button
        type="button"
        class="rate-chip ark-mono"
        title="Playback speed (great for audiobooks & lectures)"
        onclick={() => audioStore.cycleRate()}
      >
        {audioStore.playbackRate}×
      </button>
    </div>

    <div class="now-playing">
      <div class={["cover-frame", skin === "vinyl" && "is-disc", spinAllowed && "is-spinning"]}>
        {#if currentTrack?.cover_url}
          <img src={currentTrack.cover_url} alt={currentTrack.album} />
        {:else}
          <div class="cover-fallback">
            <span class="cover-glyph ark-mono">{currentTrack ? currentTrack.ext.toUpperCase() : "♪"}</span>
          </div>
        {/if}
        {#if skin === "vinyl"}
          <span class="disc-hole" aria-hidden="true"></span>
        {/if}
      </div>

      <div class="track-meta">
        <strong class="track-title" title={currentTrack?.title ?? "Nothing playing"}>
          {currentTrack?.title ?? "Select a track"}
        </strong>
        <span class="track-sub">
          {#if currentTrack}
            {currentTrack.artist || currentTrack.folder_label}
            {#if currentTrack.album && currentTrack.album !== currentTrack.folder_label}
              · {currentTrack.album}
            {/if}
          {:else}
            FLAC · MP3 · OGG · Opus · WAV · M4A
          {/if}
        </span>
        {#if currentTrack}
          <div class="meta-badges ark-mono">
            <span>{currentTrack.ext.toUpperCase()}</span>
            <span>{fmtSize(currentTrack.size_bytes)}</span>
            <span>{currentTrack.is_internal ? "ARK" : "EXT"}</span>
          </div>
        {/if}
      </div>
    </div>

    {#if skin === "terminal"}
      <div class="tui-progress ark-mono">
        <span>{fmtTime(audioStore.currentTime)}</span>
        <span class="tui-bar-text">{tuiBar(audioStore.progressRatio, isFloating ? 16 : 24)}</span>
        <span>{fmtTime(audioStore.duration)}</span>
      </div>
    {/if}

    <div class="seek-row">
      {#if skin !== "terminal"}
        <span class="time-label ark-mono">{fmtTime(audioStore.currentTime)}</span>
      {/if}
      <input
        id="ark-audio-seek"
        type="range"
        min="0"
        max={Math.max(1, audioStore.duration)}
        step="0.5"
        value={audioStore.currentTime}
        style="--fill-pct: {progressPct}%;"
        aria-label="Seek track position"
        oninput={(e) => audioStore.seek(Number((e.currentTarget as HTMLInputElement).value))}
      />
      {#if skin !== "terminal"}
        <span class="time-label ark-mono">{fmtTime(audioStore.duration)}</span>
      {/if}
    </div>

    <div class="transport-row">
      <button
        type="button"
        class={["ctrl-btn ghost", audioStore.shuffle && "is-on"]}
        title="Shuffle"
        onclick={() => audioStore.toggleShuffle()}
      >
        SHF
      </button>

      <button
        type="button"
        class="ctrl-btn"
        title="Previous track"
        onclick={() => audioStore.prev()}
      >
        <ArkIcon name="ui-chevron-left" size={18} motionTier="off" />
      </button>

      <button
        type="button"
        class="ctrl-btn play-main"
        title={audioStore.playing ? "Pause" : "Play"}
        onclick={() => audioStore.togglePlay()}
      >
        <ArkIcon name={audioStore.playing ? "act-pause" : "act-play"} size={20} motionTier="off" />
      </button>

      <button
        type="button"
        class="ctrl-btn"
        title="Next track"
        onclick={() => audioStore.next(false)}
      >
        <ArkIcon name="ui-chevron-right" size={18} motionTier="off" />
      </button>

      <button
        type="button"
        class={["ctrl-btn ghost", audioStore.repeatMode !== "off" && "is-on"]}
        title="Repeat mode"
        onclick={() => audioStore.cycleRepeat()}
      >
        {audioStore.repeatMode === "one" ? "REP1" : "REP"}
      </button>
    </div>

    <div class="volume-row">
      <button
        type="button"
        class="vol-btn ark-mono"
        title={audioStore.muted ? "Unmute" : "Mute"}
        onclick={() => audioStore.toggleMute()}
      >
        {audioStore.muted || audioStore.volume === 0 ? "MUTE" : `VOL ${Math.round(audioStore.volume * 100)}%`}
      </button>
      <input
        id="ark-audio-vol"
        type="range"
        min="0"
        max="1"
        step="0.02"
        value={audioStore.muted ? 0 : audioStore.volume}
        aria-label="Volume"
        oninput={(e) => audioStore.setVolume(Number((e.currentTarget as HTMLInputElement).value))}
      />
    </div>

    {#if audioStore.error}
      <div class="player-err">{audioStore.error}</div>
    {/if}
  </section>

  <section class="library-card">
    <div class="lib-toolbar">
      <input
        id="ark-audio-search"
        type="search"
        class="lib-search"
        placeholder="Filter tracks, artists, albums…"
        bind:value={audioStore.searchQuery}
      />
      <div class="lib-actions">
        <button type="button" class="ark-btn" onclick={() => void handleAddFolder()}>
          <ArkIcon name="ui-plus" size={13} motionTier="off" />
          Folder
        </button>
        <button type="button" class="ark-btn" onclick={() => void handleImportTrack()}>
          Import
        </button>
        <button
          type="button"
          class="ark-btn icon-only"
          title="Rescan audio folders"
          onclick={() => void audioStore.refreshLibrary()}
        >
          <ArkIcon name="ui-refresh" size={13} motionTier="off" />
        </button>
      </div>
    </div>

    <div class="folder-chips">
      <button
        type="button"
        class={["folder-chip", audioStore.activeFolderFilter === "all" && "active"]}
        onclick={() => (audioStore.activeFolderFilter = "all")}
      >
        All ({audioStore.library?.tracks.length ?? 0})
      </button>

      {#each folders as f}
        <div class={["folder-chip-wrap", (audioStore.activeFolderFilter === f.path || (f.is_internal && audioStore.activeFolderFilter === "internal")) && "active"]}>
          <button
            type="button"
            class="chip-main"
            title={f.path}
            onclick={() => (audioStore.activeFolderFilter = f.is_internal ? "internal" : f.path)}
          >
            {f.label} ({f.track_count})
          </button>
          {#if !f.is_internal}
            <button
              type="button"
              class="chip-remove"
              title="Remove external folder from list (files stay untouched)"
              onclick={() => void audioStore.removeFolder(f.path)}
            >
              ×
            </button>
          {/if}
        </div>
      {/each}
    </div>

    <div class="track-list">
      {#if audioStore.loading}
        <div class="empty-msg">Scanning audio library…</div>
      {:else if tracks.length === 0}
        <div class="empty-msg">
          <strong>No audio files found yet.</strong>
          <span>Click <b>+ Folder</b> to mount any music folder on your PC, or <b>Import</b> to copy tracks into your portable ARK library.</span>
        </div>
      {:else}
        {#each tracks as track (track.id)}
          <button
            type="button"
            class={["track-row", audioStore.currentTrackId === track.id && "is-active"]}
            onclick={() => audioStore.playTrack(track, tracks)}
          >
            <span class="row-icon ark-mono">
              {#if audioStore.currentTrackId === track.id && audioStore.playing}
                ▶
              {:else}
                ♪
              {/if}
            </span>
            <span class="row-main">
              <strong>{track.title}</strong>
              <small>
                {track.artist || track.folder_label}
                {#if track.album && track.album !== track.folder_label} · {track.album}{/if}
              </small>
            </span>
            <span class="row-meta ark-mono">{track.ext.toUpperCase()}</span>
          </button>
        {/each}
      {/if}
    </div>
  </section>
</div>

<style>
  .player-shell {
    height: 100%;
    padding: 16px;
    display: grid;
    grid-template-columns: minmax(290px, 360px) minmax(0, 1fr);
    gap: 14px;
    overflow: auto;
    align-items: start;
  }
  .player-shell.is-floating {
    grid-template-columns: 1fr;
    padding: 12px;
    gap: 10px;
  }
  @media (max-width: 780px) {
    .player-shell {
      grid-template-columns: 1fr;
      padding: 12px;
      gap: 10px;
    }
  }

  .deck-card,
  .library-card {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 16px;
    display: grid;
    gap: 14px;
  }
  .library-card {
    min-height: 260px;
    max-height: calc(100vh - 150px);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .player-shell.is-floating .library-card {
    max-height: 250px;
  }

  /* Built-in pure-CSS styles (zero runtime overhead!) */
  .skin-vinyl .deck-card {
    background: radial-gradient(circle at top left, color-mix(in srgb, var(--ark-accent) 14%, var(--ark-bg-card)), var(--ark-bg-card) 70%);
    border-color: color-mix(in srgb, var(--ark-accent) 35%, var(--ark-line));
  }
  .skin-terminal .deck-card,
  .skin-terminal .library-card {
    font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace;
    border-style: dashed;
    border-color: var(--ark-line-strong);
    background: var(--ark-bg-elev);
  }

  .deck-top-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .skin-tabs {
    display: flex;
    gap: 4px;
  }
  .skin-pill {
    padding: 3px 9px;
    font-size: 11px;
    font-weight: 600;
    border-radius: 99px;
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
    background: transparent;
  }
  .skin-pill.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
  }
  .rate-chip {
    padding: 3px 8px;
    font-size: 11px;
    border-radius: var(--ark-radius-sm);
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }

  .now-playing {
    display: flex;
    gap: 14px;
    align-items: center;
  }
  .cover-frame {
    width: 78px;
    height: 78px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    overflow: hidden;
    flex-shrink: 0;
    position: relative;
    display: grid;
    place-items: center;
  }
  .cover-frame img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .cover-frame.is-disc {
    border-radius: 50%;
    border: 3px solid var(--ark-ink);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.25);
  }
  @keyframes arkSpin {
    from {
      transform: rotate(0deg);
    }
    to {
      transform: rotate(360deg);
    }
  }
  .cover-frame.is-spinning {
    animation: arkSpin 14s linear infinite;
  }
  .disc-hole {
    position: absolute;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--ark-bg-card);
    border: 2px solid var(--ark-line-strong);
  }
  .cover-fallback {
    width: 100%;
    height: 100%;
    display: grid;
    place-items: center;
    background: color-mix(in srgb, var(--ark-accent) 12%, var(--ark-bg-elev));
  }
  .cover-glyph {
    font-size: 16px;
    font-weight: 700;
    color: var(--ark-accent);
  }

  .track-meta {
    min-width: 0;
    display: grid;
    gap: 4px;
  }
  .track-title {
    font-size: 15px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .track-sub {
    font-size: 12px;
    color: var(--ark-ink-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .meta-badges {
    display: flex;
    gap: 5px;
    flex-wrap: wrap;
    font-size: 10.5px;
  }
  .meta-badges span {
    padding: 1px 6px;
    border-radius: 4px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
  }

  .tui-progress {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 6px;
    font-size: 11.5px;
    color: var(--ark-accent);
  }
  .tui-bar-text {
    letter-spacing: -0.02em;
    overflow: hidden;
    white-space: nowrap;
  }

  .seek-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .seek-row input[type="range"] {
    flex: 1;
    accent-color: var(--ark-accent);
    height: 20px;
  }
  .time-label {
    font-size: 11px;
    color: var(--ark-ink-muted);
    min-width: 34px;
    text-align: center;
  }

  .transport-row {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 10px;
  }
  .ctrl-btn {
    min-width: 40px;
    min-height: 40px;
    display: grid;
    place-items: center;
    border-radius: 50%;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    color: var(--ark-ink);
  }
  .ctrl-btn.play-main {
    min-width: 50px;
    min-height: 50px;
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
  }
  .ctrl-btn.ghost {
    border-radius: var(--ark-radius-sm);
    font-size: 10.5px;
    font-weight: 700;
    padding: 0 8px;
    color: var(--ark-ink-muted);
    background: transparent;
  }
  .ctrl-btn.ghost.is-on {
    color: var(--ark-accent);
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 12%, transparent);
  }

  .volume-row {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .volume-row input[type="range"] {
    flex: 1;
    accent-color: var(--ark-accent);
  }
  .vol-btn {
    font-size: 10.5px;
    min-width: 62px;
    padding: 3px 6px;
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-elev);
    color: var(--ark-ink-muted);
  }

  .player-err {
    font-size: 12px;
    color: var(--ark-danger);
    padding: 7px 10px;
    border-radius: var(--ark-radius-sm);
    border: 1px solid color-mix(in srgb, var(--ark-danger) 40%, transparent);
  }

  .lib-toolbar {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    align-items: center;
  }
  .lib-search {
    flex: 1;
    min-width: 160px;
  }
  .lib-actions {
    display: flex;
    gap: 6px;
  }
  .lib-actions .icon-only {
    padding: 6px 8px;
  }

  .folder-chips {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }
  .folder-chip,
  .folder-chip-wrap {
    display: inline-flex;
    align-items: center;
    font-size: 11.5px;
    border-radius: 99px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    color: var(--ark-ink-muted);
  }
  .folder-chip {
    padding: 3px 10px;
  }
  .folder-chip-wrap .chip-main {
    padding: 3px 9px;
    background: transparent;
    border: none;
    color: inherit;
    font-size: 11.5px;
  }
  .folder-chip-wrap .chip-remove {
    padding: 2px 7px 2px 2px;
    background: transparent;
    border: none;
    color: inherit;
    font-size: 13px;
    opacity: 0.7;
  }
  .folder-chip-wrap .chip-remove:hover {
    opacity: 1;
    color: var(--ark-danger);
  }
  .folder-chip.active,
  .folder-chip-wrap.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
  }

  .track-list {
    flex: 1;
    overflow-y: auto;
    display: grid;
    align-content: start;
    gap: 4px;
    padding-right: 2px;
  }
  .track-row {
    display: flex;
    align-items: center;
    gap: 10px;
    width: 100%;
    text-align: left;
    padding: 8px 10px;
    min-height: 44px;
    border-radius: var(--ark-radius-sm);
    border: 1px solid transparent;
    background: transparent;
    color: var(--ark-ink);
  }
  .track-row:hover {
    background: var(--ark-bg-elev);
  }
  .track-row.is-active {
    background: color-mix(in srgb, var(--ark-accent) 14%, var(--ark-bg-elev));
    border-color: color-mix(in srgb, var(--ark-accent) 45%, transparent);
  }
  .row-icon {
    width: 18px;
    text-align: center;
    color: var(--ark-accent);
    font-size: 12px;
    flex-shrink: 0;
  }
  .row-main {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 1px;
  }
  .row-main strong {
    font-size: 13px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row-main small {
    font-size: 11px;
    color: var(--ark-ink-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row-meta {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
    flex-shrink: 0;
  }

  .empty-msg {
    padding: 26px 14px;
    text-align: center;
    color: var(--ark-ink-muted);
    font-size: 12.5px;
    display: grid;
    gap: 6px;
  }
</style>
