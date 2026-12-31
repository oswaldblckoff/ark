export type TimerMode = "focus" | "stopwatch";

export interface TimerLap {
  index: number;
  elapsedMs: number;
  deltaMs: number;
}

class FocusTimerStore {
  mode = $state<TimerMode>("focus");
  running = $state(false);
  presetMinutes = $state(25);
  remainingMs = $state(25 * 60 * 1000);
  elapsedMs = $state(0);
  laps = $state<TimerLap[]>([]);
  completedSessions = $state(0);
  soundEnabled = $state(true);

  private ticker: ReturnType<typeof setInterval> | null = null;
  private lastTickAt = 0;

  get hasActiveIndicator(): boolean {
    if (this.running) return true;
    if (this.mode === "focus") return this.remainingMs < this.presetMinutes * 60 * 1000;
    return this.elapsedMs > 0;
  }

  get progressRatio(): number {
    if (this.mode === "stopwatch") return 0;
    const total = this.presetMinutes * 60 * 1000;
    if (total <= 0) return 0;
    return Math.min(1, Math.max(0, 1 - this.remainingMs / total));
  }

  get formattedTime(): string {
    const ms = this.mode === "focus" ? Math.max(0, this.remainingMs) : Math.max(0, this.elapsedMs);
    const totalSec = Math.floor(ms / 1000);
    const hrs = Math.floor(totalSec / 3600);
    const mins = Math.floor((totalSec % 3600) / 60);
    const secs = totalSec % 60;
    const pad = (n: number) => String(n).padStart(2, "0");
    return hrs > 0 ? `${hrs}:${pad(mins)}:${pad(secs)}` : `${pad(mins)}:${pad(secs)}`;
  }

  private playChime() {
    if (!this.soundEnabled || typeof window === "undefined") return;
    try {
      const AudioCtx =
        window.AudioContext ||
        (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
      if (!AudioCtx) return;
      const ctx = new AudioCtx();
      const notes = [523.25, 659.25, 783.99];
      notes.forEach((freq, i) => {
        const osc = ctx.createOscillator();
        const gain = ctx.createGain();
        osc.type = "sine";
        osc.frequency.value = freq;
        const start = ctx.currentTime + i * 0.14;
        gain.gain.setValueAtTime(0.001, start);
        gain.gain.exponentialRampToValueAtTime(0.09, start + 0.03);
        gain.gain.exponentialRampToValueAtTime(0.001, start + 0.45);
        osc.connect(gain);
        gain.connect(ctx.destination);
        osc.start(start);
        osc.stop(start + 0.48);
      });
    } catch {}
  }

  private clearTicker() {
    if (this.ticker) {
      clearInterval(this.ticker);
      this.ticker = null;
    }
  }

  setMode(next: TimerMode) {
    if (this.mode === next) return;
    this.pause();
    this.mode = next;
  }

  setPreset(minutes: number) {
    const clamped = Math.min(180, Math.max(1, Math.round(minutes)));
    this.pause();
    this.mode = "focus";
    this.presetMinutes = clamped;
    this.remainingMs = clamped * 60 * 1000;
  }

  toggleRun() {
    if (this.running) {
      this.pause();
    } else {
      this.start();
    }
  }

  start() {
    if (this.running) return;
    if (this.mode === "focus" && this.remainingMs <= 0) {
      this.remainingMs = this.presetMinutes * 60 * 1000;
    }
    this.running = true;
    this.lastTickAt = Date.now();
    this.ticker = setInterval(() => {
      const now = Date.now();
      const dt = Math.max(0, now - this.lastTickAt);
      this.lastTickAt = now;
      if (this.mode === "focus") {
        this.remainingMs = Math.max(0, this.remainingMs - dt);
        if (this.remainingMs === 0) {
          this.pause();
          this.completedSessions += 1;
          this.playChime();
        }
      } else {
        this.elapsedMs += dt;
      }
    }, 250);
  }

  pause() {
    this.running = false;
    this.clearTicker();
  }

  reset() {
    this.pause();
    if (this.mode === "focus") {
      this.remainingMs = this.presetMinutes * 60 * 1000;
    } else {
      this.elapsedMs = 0;
      this.laps = [];
    }
  }

  addLap() {
    if (this.mode !== "stopwatch" || this.elapsedMs <= 0) return;
    const prevElapsed = this.laps[0]?.elapsedMs ?? 0;
    this.laps = [
      {
        index: this.laps.length + 1,
        elapsedMs: this.elapsedMs,
        deltaMs: this.elapsedMs - prevElapsed,
      },
      ...this.laps.slice(0, 49),
    ];
  }

  formatMs(ms: number): string {
    const totalSec = Math.floor(ms / 1000);
    const mins = Math.floor(totalSec / 60);
    const secs = totalSec % 60;
    const tenths = Math.floor((ms % 1000) / 100);
    return `${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}.${tenths}`;
  }
}

export const timerStore = new FocusTimerStore();
