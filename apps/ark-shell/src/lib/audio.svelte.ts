import { invoke } from "@tauri-apps/api/core";
import type { AudioLibrarySnapshot, AudioTrackInfo, PlayerSkinId } from "./types";

const PREFS_KEY = "ark.audio.prefs.v1";
const RESUME_KEY = "ark.audio.resume.v1";
const RATES = [0.75, 1, 1.25, 1.5, 2] as const;

export type RepeatMode = "off" | "all" | "one";

interface AudioPrefs {
  volume: number;
  playbackRate: number;
  shuffle: boolean;
  repeatMode: RepeatMode;
  skin: PlayerSkinId;
}

function loadPrefs(): AudioPrefs {
  const defaults: AudioPrefs = {
    volume: 0.85,
    playbackRate: 1,
    shuffle: false,
    repeatMode: "all",
    skin: "minimal",
  };
  if (typeof localStorage === "undefined") return defaults;
  try {
    const raw = localStorage.getItem(PREFS_KEY);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw) as Partial<AudioPrefs>;
    return {
      volume: typeof parsed.volume === "number" ? Math.min(1, Math.max(0, parsed.volume)) : 0.85,
      playbackRate: typeof parsed.playbackRate === "number" ? parsed.playbackRate : 1,
      shuffle: Boolean(parsed.shuffle),
      repeatMode:
        parsed.repeatMode === "off" || parsed.repeatMode === "one" || parsed.repeatMode === "all"
          ? parsed.repeatMode
          : "all",
      skin:
        parsed.skin === "minimal" || parsed.skin === "vinyl" || parsed.skin === "terminal"
          ? parsed.skin
          : "minimal",
    };
  } catch {
    return defaults;
  }
}

function loadResumeMap(): Record<string, number> {
  if (typeof localStorage === "undefined") return {};
  try {
    const raw = localStorage.getItem(RESUME_KEY);
    return raw ? (JSON.parse(raw) as Record<string, number>) : {};
  } catch {
    return {};
  }
}

const initialPrefs = loadPrefs();

class AudioPlayerStore {
  library = $state<AudioLibrarySnapshot | null>(null);
  loading = $state(false);
  error = $state<string | null>(null);

  currentTrackId = $state<string | null>(null);
  queueIds = $state<string[]>([]);
  playing = $state(false);
  currentTime = $state(0);
  duration = $state(0);

  volume = $state(initialPrefs.volume);
  muted = $state(false);
  playbackRate = $state(initialPrefs.playbackRate);
  shuffle = $state(initialPrefs.shuffle);
  repeatMode = $state<RepeatMode>(initialPrefs.repeatMode);
  skin = $state<PlayerSkinId>(initialPrefs.skin);

  activeFolderFilter = $state<string>("all");
  searchQuery = $state("");

  private audioEl: HTMLAudioElement | null = null;
  private resumeMap: Record<string, number> = loadResumeMap();
  private lastResumeSaveAt = 0;

  get currentTrack(): AudioTrackInfo | null {
    if (!this.currentTrackId || !this.library) return null;
    return this.library.tracks.find((t) => t.id === this.currentTrackId) ?? null;
  }

  get filteredTracks(): AudioTrackInfo[] {
    const all = this.library?.tracks ?? [];
    const needle = this.searchQuery.trim().toLowerCase();
    return all.filter((t) => {
      if (this.activeFolderFilter === "internal" && !t.is_internal) return false;
      if (
        this.activeFolderFilter !== "all" &&
        this.activeFolderFilter !== "internal" &&
        t.folder_path !== this.activeFolderFilter
      ) {
        return false;
      }
      if (!needle) return true;
      return (
        t.title.toLowerCase().includes(needle) ||
        t.artist.toLowerCase().includes(needle) ||
        t.album.toLowerCase().includes(needle) ||
        t.ext.toLowerCase().includes(needle)
      );
    });
  }

  get progressRatio(): number {
    if (!Number.isFinite(this.duration) || this.duration <= 0) return 0;
    return Math.min(1, Math.max(0, this.currentTime / this.duration));
  }

  private persistPrefs() {
    if (typeof localStorage === "undefined") return;
    try {
      const payload: AudioPrefs = {
        volume: this.volume,
        playbackRate: this.playbackRate,
        shuffle: this.shuffle,
        repeatMode: this.repeatMode,
        skin: this.skin,
      };
      localStorage.setItem(PREFS_KEY, JSON.stringify(payload));
    } catch {}
  }

  private persistResume(trackId: string, timeSec: number, durSec: number) {
    if (typeof localStorage === "undefined") return;
    if (durSec <= 600) return; // Persist resume position only for long tracks/audiobooks/lectures
    if (timeSec < 10 || timeSec >= durSec - 10) {
      delete this.resumeMap[trackId];
    } else {
      this.resumeMap[trackId] = Math.floor(timeSec);
    }
    try {
      localStorage.setItem(RESUME_KEY, JSON.stringify(this.resumeMap));
    } catch {}
  }

  private ensureAudio(): HTMLAudioElement | null {
    if (typeof window === "undefined" || typeof Audio === "undefined") return null;
    if (this.audioEl) return this.audioEl;

    const el = new Audio();
    el.preload = "metadata";
    el.volume = this.muted ? 0 : this.volume;
    el.playbackRate = this.playbackRate;

    el.addEventListener("timeupdate", () => {
      this.currentTime = el.currentTime || 0;
      const now = Date.now();
      if (this.currentTrackId && now - this.lastResumeSaveAt > 5000) {
        this.lastResumeSaveAt = now;
        this.persistResume(this.currentTrackId, el.currentTime || 0, el.duration || 0);
      }
    });
    el.addEventListener("loadedmetadata", () => {
      this.duration = Number.isFinite(el.duration) ? el.duration : 0;
      if (this.currentTrackId && this.duration > 600) {
        const savedPos = this.resumeMap[this.currentTrackId];
        if (savedPos && savedPos < this.duration - 10) {
          el.currentTime = savedPos;
          this.currentTime = savedPos;
        }
      }
    });
    el.addEventListener("play", () => {
      this.playing = true;
      this.syncMediaSessionPlaybackState();
    });
    el.addEventListener("pause", () => {
      this.playing = false;
      this.syncMediaSessionPlaybackState();
    });
    el.addEventListener("ended", () => {
      if (this.currentTrackId) {
        this.persistResume(this.currentTrackId, 0, el.duration || 0);
      }
      if (this.repeatMode === "one") {
        el.currentTime = 0;
        void el.play().catch(() => {});
      } else {
        this.next(true);
      }
    });
    el.addEventListener("error", () => {
      this.error = "Unable to decode or stream this audio file.";
      this.playing = false;
    });

    this.registerMediaSessionHandlers();
    this.audioEl = el;
    return el;
  }

  private registerMediaSessionHandlers() {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    const ms = navigator.mediaSession;
    try {
      ms.setActionHandler("play", () => this.togglePlay());
      ms.setActionHandler("pause", () => this.togglePlay());
      ms.setActionHandler("previoustrack", () => this.prev());
      ms.setActionHandler("nexttrack", () => this.next(false));
      ms.setActionHandler("seekto", (details) => {
        if (typeof details.seekTime === "number") this.seek(details.seekTime);
      });
    } catch {}
  }

  private syncMediaSessionMetadata(track: AudioTrackInfo) {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    try {
      const artwork = track.cover_url ? [{ src: track.cover_url, sizes: "512x512" }] : [];
      navigator.mediaSession.metadata = new MediaMetadata({
        title: track.title,
        artist: track.artist || track.folder_label,
        album: track.album,
        artwork,
      });
    } catch {}
  }

  private syncMediaSessionPlaybackState() {
    if (typeof navigator === "undefined" || !("mediaSession" in navigator)) return;
    try {
      navigator.mediaSession.playbackState = this.playing ? "playing" : "paused";
    } catch {}
  }

  async refreshLibrary() {
    this.loading = true;
    this.error = null;
    try {
      this.library = await invoke<AudioLibrarySnapshot>("list_audio_library");
      if (this.queueIds.length === 0 && this.library.tracks.length > 0) {
        this.queueIds = this.library.tracks.map((t) => t.id);
      }
    } catch (err) {
      this.error = String(err);
    } finally {
      this.loading = false;
    }
  }

  async addFolder(path: string) {
    this.loading = true;
    this.error = null;
    try {
      this.library = await invoke<AudioLibrarySnapshot>("add_audio_folder", { path });
      this.activeFolderFilter = path;
      this.queueIds = this.filteredTracks.map((t) => t.id);
    } catch (err) {
      this.error = String(err);
    } finally {
      this.loading = false;
    }
  }

  async removeFolder(path: string) {
    this.loading = true;
    this.error = null;
    try {
      this.library = await invoke<AudioLibrarySnapshot>("remove_audio_folder", { path });
      if (this.activeFolderFilter === path) {
        this.activeFolderFilter = "all";
      }
    } catch (err) {
      this.error = String(err);
    } finally {
      this.loading = false;
    }
  }

  async importFile(sourcePath: string) {
    this.loading = true;
    this.error = null;
    try {
      this.library = await invoke<AudioLibrarySnapshot>("import_audio_file_to_internal", {
        sourcePath,
      });
      this.activeFolderFilter = "internal";
      this.queueIds = this.filteredTracks.map((t) => t.id);
    } catch (err) {
      this.error = String(err);
    } finally {
      this.loading = false;
    }
  }

  playTrack(track: AudioTrackInfo, customQueue?: AudioTrackInfo[]) {
    const el = this.ensureAudio();
    if (!el) return;
    this.error = null;
    if (customQueue && customQueue.length > 0) {
      this.queueIds = customQueue.map((t) => t.id);
    } else if (this.queueIds.length === 0) {
      this.queueIds = this.filteredTracks.map((t) => t.id);
    }

    const sameTrack = this.currentTrackId === track.id;
    this.currentTrackId = track.id;
    if (!sameTrack) {
      this.currentTime = 0;
      this.duration = 0;
      el.src = track.stream_url;
      el.playbackRate = this.playbackRate;
      el.volume = this.muted ? 0 : this.volume;
    }
    this.syncMediaSessionMetadata(track);
    void el.play().catch((err) => {
      this.error = `Playback blocked: ${String(err)}`;
    });
  }

  togglePlay() {
    const el = this.ensureAudio();
    if (!el) return;
    if (!this.currentTrack) {
      const first = this.filteredTracks[0] ?? this.library?.tracks[0];
      if (first) this.playTrack(first, this.filteredTracks);
      return;
    }
    if (el.paused) {
      void el.play().catch(() => {});
    } else {
      el.pause();
    }
  }

  next(fromEnded = false) {
    const tracks = this.library?.tracks ?? [];
    if (tracks.length === 0) return;
    const activeQueue =
      this.queueIds.length > 0 ? this.queueIds : tracks.map((t) => t.id);
    const idx = this.currentTrackId ? activeQueue.indexOf(this.currentTrackId) : -1;

    let targetId: string | null = null;
    if (this.shuffle && activeQueue.length > 1) {
      let randIdx = Math.floor(Math.random() * activeQueue.length);
      if (randIdx === idx) randIdx = (randIdx + 1) % activeQueue.length;
      targetId = activeQueue[randIdx];
    } else if (idx >= 0 && idx + 1 < activeQueue.length) {
      targetId = activeQueue[idx + 1];
    } else if (!fromEnded || this.repeatMode === "all") {
      targetId = activeQueue[0];
    }

    if (!targetId) {
      this.playing = false;
      return;
    }
    const targetTrack = tracks.find((t) => t.id === targetId);
    if (targetTrack) this.playTrack(targetTrack);
  }

  prev() {
    const el = this.ensureAudio();
    if (el && el.currentTime > 3) {
      this.seek(0);
      return;
    }
    const tracks = this.library?.tracks ?? [];
    if (tracks.length === 0) return;
    const activeQueue =
      this.queueIds.length > 0 ? this.queueIds : tracks.map((t) => t.id);
    const idx = this.currentTrackId ? activeQueue.indexOf(this.currentTrackId) : 0;
    const prevIdx = (idx - 1 + activeQueue.length) % activeQueue.length;
    const targetTrack = tracks.find((t) => t.id === activeQueue[prevIdx]);
    if (targetTrack) this.playTrack(targetTrack);
  }

  seek(seconds: number) {
    const el = this.ensureAudio();
    if (!el || !Number.isFinite(seconds)) return;
    const maxSec = Number.isFinite(el.duration) && el.duration > 0 ? el.duration : seconds;
    const clamped = Math.max(0, Math.min(maxSec, seconds));
    el.currentTime = clamped;
    this.currentTime = clamped;
  }

  setVolume(val: number) {
    const clamped = Math.min(1, Math.max(0, val));
    this.volume = clamped;
    this.muted = clamped === 0;
    if (this.audioEl) {
      this.audioEl.volume = this.muted ? 0 : this.volume;
    }
    this.persistPrefs();
  }

  toggleMute() {
    this.muted = !this.muted;
    if (this.audioEl) {
      this.audioEl.volume = this.muted ? 0 : this.volume;
    }
  }

  cycleRate() {
    const idx = RATES.indexOf(this.playbackRate as (typeof RATES)[number]);
    const nextRate = RATES[(idx + 1) % RATES.length];
    this.playbackRate = nextRate;
    if (this.audioEl) this.audioEl.playbackRate = nextRate;
    this.persistPrefs();
  }

  toggleShuffle() {
    this.shuffle = !this.shuffle;
    this.persistPrefs();
  }

  cycleRepeat() {
    this.repeatMode =
      this.repeatMode === "off" ? "all" : this.repeatMode === "all" ? "one" : "off";
    this.persistPrefs();
  }

  setSkin(skin: PlayerSkinId) {
    this.skin = skin;
    this.persistPrefs();
  }
}

export const audioStore = new AudioPlayerStore();
