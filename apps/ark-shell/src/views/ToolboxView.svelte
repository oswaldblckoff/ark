<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { audioStore } from "../lib/audio.svelte";
  import { timerStore } from "../lib/timer.svelte";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { MiniToolId, MotionTier } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";
  import AudioPlayerApp from "./toolbox/AudioPlayerApp.svelte";
  import FocusTimerApp from "./toolbox/FocusTimerApp.svelte";

  interface Props {
    initialMiniTool?: MiniToolId;
    isFloating?: boolean;
    motionTier: MotionTier;
  }

  let { initialMiniTool, isFloating = false, motionTier }: Props = $props();

  interface MiniAppDef {
    id: MiniToolId;
    title: string;
    subtitle: string;
    badge: string;
    icon: string;
    category: "media" | "utility" | "dev";
  }

  const MINI_APPS: MiniAppDef[] = [
    {
      id: "player",
      title: "Audio & Music Player",
      subtitle: "FLAC, MP3, OGG, Opus, WAV & M4A from external folders or ARK Library with background play.",
      badge: "AUDIO",
      icon: "act-play",
      category: "media",
    },
    {
      id: "timer",
      title: "Focus Timer & Stopwatch",
      subtitle: "Background Pomodoro sessions, custom countdowns, stopwatch laps & gentle WebAudio chime.",
      badge: "FOCUS",
      icon: "status-indexing",
      category: "media",
    },
    {
      id: "calc",
      title: "Scientific Calculator",
      subtitle: "Trig, logs, constants (pi, e), hex literals & interactive keypad tape.",
      badge: "MATH",
      icon: "tool-calc",
      category: "utility",
    },
    {
      id: "units",
      title: "Physical Unit Converter",
      subtitle: "Pressure, length, mass, temperature, energy, speed & digital data.",
      badge: "PHYSICS",
      icon: "tool-units",
      category: "utility",
    },
    {
      id: "cyber",
      title: "Cyber & Crypto Studio",
      subtitle: "Offline SHA-256, FNV-1a 64-bit, Base64, Hex, URL & JSON formatter.",
      badge: "CRYPTO",
      icon: "tool-cyber",
      category: "dev",
    },
    {
      id: "radix",
      title: "Radix & Bit Inspector",
      subtitle: "Live synchronized Decimal, Hex (0x), Binary (0b) & Octal converter.",
      badge: "DEV",
      icon: "tool-cyber",
      category: "dev",
    },
    {
      id: "ref",
      title: "Field & Radio Reference",
      subtitle: "Morse code, NATO phonetic alphabet, SI prefixes & emergency radio.",
      badge: "FIELD",
      icon: "tool-reference",
      category: "utility",
    },
  ];

  // Organic windowing: Toolbox Hub (`initialMiniTool` undefined) opens each mini-app
  // as its own dedicated tab (or floating mini-window on desktop) without nested tabs!
  const activeApp = $derived<MiniToolId | null>(initialMiniTool ?? null);
  let hubSearch = $state("");
  let hubCategory = $state<"all" | "media" | "utility" | "dev">("all");
  let copiedMsg = $state<string | null>(null);

  const filteredHubApps = $derived.by(() => {
    const q = hubSearch.trim().toLowerCase();
    return MINI_APPS.filter((a) => {
      if (hubCategory !== "all" && a.category !== hubCategory) return false;
      if (!q) return true;
      return (
        a.title.toLowerCase().includes(q) ||
        a.subtitle.toLowerCase().includes(q) ||
        a.badge.toLowerCase().includes(q)
      );
    });
  });

  function flashCopied(label: string) {
    copiedMsg = label;
    setTimeout(() => {
      if (copiedMsg === label) copiedMsg = null;
    }, 1800);
  }

  function openMiniAppTab(app: MiniAppDef) {
    workspaceStore.openView("toolbox", {
      miniTool: app.id,
      title: app.title,
      icon: app.icon,
    });
  }

  function popOutApp(app: MiniAppDef) {
    workspaceStore.openView("toolbox", {
      miniTool: app.id,
      title: app.title,
      icon: app.icon,
      inFloating: true,
    });
  }

  function liveStatusFor(id: MiniToolId): string | null {
    if (id === "player" && audioStore.playing) return "Playing";
    if (id === "player" && audioStore.currentTrack) return "Loaded";
    if (id === "timer" && timerStore.running) return timerStore.formattedTime;
    return null;
  }

  // --- 1. Scientific Calculator State ---
  let expr = $state("sin(pi / 4) * 2^10");
  let livePreview = $state("");
  let history = $state<{ expr: string; out: string }[]>([]);
  let calcErr = $state<string | null>(null);

  const CALC_KEYS = [
    ["sin(", "cos(", "tan(", "sqrt(", "^"],
    ["(", ")", "pi", "e", "/"],
    ["7", "8", "9", "ln(", "*"],
    ["4", "5", "6", "0x", "-"],
    ["1", "2", "3", ".", "+"],
  ];

  async function evaluateCalc(pushHistory = true) {
    if (!expr.trim()) {
      livePreview = "";
      return;
    }
    calcErr = null;
    try {
      const res = await invoke<{ formatted: string; hex_int: string | null }>(
        "eval_scientific_calc",
        { expression: expr.trim() },
      );
      const out = res.hex_int ? `${res.formatted}  [${res.hex_int}]` : res.formatted;
      livePreview = out;
      if (pushHistory) {
        history = [{ expr: expr.trim(), out }, ...history.filter((h) => h.expr !== expr.trim()).slice(0, 11)];
      }
    } catch (err) {
      if (pushHistory) calcErr = String(err);
    }
  }

  function pressCalcToken(tok: string) {
    expr = `${expr}${tok}`;
    void evaluateCalc(false);
  }

  // --- 2. Physical Unit Converter State ---
  const UNIT_PRESETS: { cat: string; units: string[]; defFrom: string; defTo: string }[] = [
    { cat: "Pressure", units: ["psi", "bar", "kpa", "pa", "atm"], defFrom: "psi", defTo: "bar" },
    { cat: "Length", units: ["km", "m", "cm", "mm", "mi", "ft", "in", "nmi"], defFrom: "km", defTo: "mi" },
    { cat: "Mass", units: ["kg", "g", "lb", "oz"], defFrom: "kg", defTo: "lb" },
    { cat: "Temp", units: ["c", "f", "k"], defFrom: "c", defTo: "f" },
    { cat: "Energy", units: ["kwh", "wh", "kj", "j", "kcal", "cal"], defFrom: "kwh", defTo: "kj" },
    { cat: "Speed", units: ["km/h", "m/s", "mph", "kn"], defFrom: "km/h", defTo: "mph" },
    { cat: "Storage", units: ["gib", "mib", "kib", "tib", "b"], defFrom: "gib", defTo: "mib" },
  ];

  let activeUnitCat = $state("Pressure");
  let unitVal = $state(100);
  let fromUnit = $state("psi");
  let toUnit = $state("bar");
  let unitResult = $state("");

  async function runUnitConvert() {
    try {
      const res = await invoke<{ formatted: string; category: string }>("convert_units_tool", {
        value: Number(unitVal),
        fromUnit,
        toUnit,
      });
      unitResult = res.formatted;
    } catch (err) {
      unitResult = String(err);
    }
  }

  function selectUnitCategory(catName: string) {
    const found = UNIT_PRESETS.find((c) => c.cat === catName);
    if (!found) return;
    activeUnitCat = found.cat;
    fromUnit = found.defFrom;
    toUnit = found.defTo;
    void runUnitConvert();
  }

  function swapUnits() {
    const tmp = fromUnit;
    fromUnit = toUnit;
    toUnit = tmp;
    void runUnitConvert();
  }

  // --- 3. Cyber & Crypto Studio State ---
  let cyberOp = $state("sha256");
  let cyberIn = $state("ARK Offline Knowledge Ecosystem");
  let cyberOut = $state("");

  const CYBER_OPS = [
    { id: "sha256", label: "SHA-256" },
    { id: "fnv1a64", label: "FNV-1a 64" },
    { id: "base64_encode", label: "Base64 Enc" },
    { id: "base64_decode", label: "Base64 Dec" },
    { id: "hex_encode", label: "Hex Enc" },
    { id: "hex_decode", label: "Hex Dec" },
    { id: "url_encode", label: "URL Enc" },
    { id: "url_decode", label: "URL Dec" },
    { id: "json_prettify", label: "JSON Format" },
  ];

  async function runCyber() {
    try {
      const res = await invoke<{ result_text: string }>("execute_cyber_tool", {
        operation: { op: cyberOp },
        input: cyberIn,
      });
      cyberOut = res.result_text;
    } catch (err) {
      cyberOut = String(err);
    }
  }

  // --- 4. Radix & Bitwise Inspector State ---
  let radixValue = $state<bigint>(255n);
  let decInput = $state("255");
  let hexInput = $state("FF");
  let binInput = $state("11111111");
  let octInput = $state("377");
  let radixErr = $state<string | null>(null);

  function syncRadixFromBigInt(v: bigint) {
    const clamped = v < 0n ? 0n : v;
    radixValue = clamped;
    decInput = clamped.toString(10);
    hexInput = clamped.toString(16).toUpperCase();
    binInput = clamped.toString(2);
    octInput = clamped.toString(8);
    radixErr = null;
  }

  function updateFromBase(raw: string, base: 10 | 16 | 2 | 8) {
    const clean = raw.trim().replace(/^0[xXbBoO]/, "").replace(/[\s_]/g, "");
    if (!clean) {
      syncRadixFromBigInt(0n);
      return;
    }
    try {
      const prefix = base === 16 ? "0x" : base === 2 ? "0b" : base === 8 ? "0o" : "";
      const parsed = BigInt(`${prefix}${clean}`);
      syncRadixFromBigInt(parsed);
    } catch {
      radixErr = `Invalid base-${base} digit sequence`;
    }
  }

  // --- 5. Field & Radio Reference State ---
  let refQuery = $state("");
  let refCategory = $state("All");
  let refItems = $state<{ category: string; key: string; value: string; notes: string }[]>([]);

  async function loadReference() {
    try {
      refItems = await invoke("lookup_quick_reference", { query: refQuery.trim() });
    } catch {}
  }

  const filteredRefItems = $derived(
    refCategory === "All"
      ? refItems
      : refItems.filter((r) => r.category.toLowerCase().includes(refCategory.toLowerCase())),
  );

  $effect(() => {
    void evaluateCalc(true);
    void runUnitConvert();
    void runCyber();
    void loadReference();
  });

  const currentAppMeta = $derived(MINI_APPS.find((a) => a.id === activeApp) ?? null);
</script>

  <div class="toolbox-shell">
  {#if activeApp === null}
    <header class="hub-header">
      <div>
        <h2>ARK Toolbox</h2>
        <p>
          Self-contained offline mini-apps. Click any app to open it as its own tab{themeStore.isMobile ? "" : ", or pop it out into a pinned floating window"}.
        </p>
      </div>
      <div class="hub-controls">
        <input
          id="ark-toolbox-search"
          type="search"
          class="hub-search"
          placeholder="Filter mini-apps…"
          bind:value={hubSearch}
        />
        <div class="hub-cats">
          {#each [
            { id: "all", label: "All" },
            { id: "media", label: "Media & Focus" },
            { id: "utility", label: "Utilities" },
            { id: "dev", label: "Dev" },
          ] as cat}
            <button
              type="button"
              class={["cat-pill", hubCategory === cat.id && "active"]}
              onclick={() => (hubCategory = cat.id as "all" | "media" | "utility" | "dev")}
            >
              {cat.label}
            </button>
          {/each}
        </div>
      </div>
    </header>

    <div class="apps-grid">
      {#each filteredHubApps as app (app.id)}
        <article class="app-card">
          <div class="app-card-top">
            <div class="app-icon-tile">
              <ArkIcon name={app.icon} size={22} {motionTier} />
            </div>
            <div style="display:flex;gap:5px;align-items:center">
              {#if liveStatusFor(app.id)}
                <span class="app-live-pill ark-mono">{liveStatusFor(app.id)}</span>
              {/if}
              <span class="app-badge ark-mono">{app.badge}</span>
            </div>
          </div>

          <div class="app-card-body">
            <strong>{app.title}</strong>
            <p>{app.subtitle}</p>
          </div>

          <div class="app-card-actions">
            <button
              type="button"
              class="ark-btn-primary"
              style="flex:1;justify-content:center"
              onclick={() => openMiniAppTab(app)}
            >
              Open
            </button>
            {#if !themeStore.isMobile}
              <button
                type="button"
                class="ark-btn"
                title="Open as compact floating mini-window"
                onclick={() => popOutApp(app)}
              >
                <ArkIcon name="ui-external-link" size={14} motionTier="off" />
              </button>
            {/if}
          </div>
        </article>
      {/each}
    </div>
  {:else}
    {#if !isFloating}
      <div class="miniapp-bar">
        <div class="bar-left">
          <button
            type="button"
            class="ark-btn"
            onclick={() => workspaceStore.openView("toolbox")}
          >
            ← Toolbox
          </button>
          {#if currentAppMeta}
            <strong class="miniapp-title">
              <ArkIcon name={currentAppMeta.icon} size={15} motionTier="off" />
              {currentAppMeta.title}
            </strong>
          {/if}
        </div>

        <div class="bar-right">
          {#if copiedMsg}
            <span class="copied-chip">{copiedMsg}</span>
          {/if}
          {#if !themeStore.isMobile && currentAppMeta}
            <button
              type="button"
              class="ark-btn"
              title="Detach this mini-app into a movable floating window"
              onclick={() => popOutApp(currentAppMeta)}
            >
              <ArkIcon name="ui-external-link" size={13} motionTier="off" />
              Pop Out
            </button>
          {/if}
        </div>
      </div>
    {/if}

    {#if activeApp === "player"}
      <div class="embedded-miniapp">
        <AudioPlayerApp {isFloating} {motionTier} />
      </div>
    {:else if activeApp === "timer"}
      <div class="embedded-miniapp">
        <FocusTimerApp />
      </div>
    {:else if activeApp === "calc"}
      <div class="miniapp-window calc-app">
        <div class="calc-screen">
          <input
            bind:value={expr}
            class="calc-input ark-mono"
            oninput={() => evaluateCalc(false)}
            onkeydown={(e) => e.key === "Enter" && evaluateCalc(true)}
            placeholder="sin(pi/4)*2^10, sqrt(2), 0xFF00 / 16…"
          />
          <div class="calc-preview ark-mono">
            {#if calcErr}
              <span style="color:var(--ark-danger)">{calcErr}</span>
            {:else if livePreview}
              <span>= {livePreview}</span>
            {:else}
              <span style="opacity:0.45">Ready</span>
            {/if}
          </div>
        </div>

        <div class="calc-layout">
          <div class="keypad">
            {#each CALC_KEYS as row}
              {#each row as key}
                <button
                  type="button"
                  class="key-btn ark-mono"
                  onclick={() => pressCalcToken(key)}
                >
                  {key}
                </button>
              {/each}
            {/each}
            <button
              type="button"
              class="key-btn ark-mono"
              onclick={() => {
                expr = "";
                livePreview = "";
                calcErr = null;
              }}
            >
              CLR
            </button>
            <button
              type="button"
              class="key-btn ark-mono"
              onclick={() => {
                expr = expr.slice(0, -1);
                void evaluateCalc(false);
              }}
            >
              ⌫
            </button>
            <button type="button" class="key-btn ark-mono" onclick={() => pressCalcToken("0")}>
              0
            </button>
            <button
              type="button"
              class="key-btn eval-key"
              style="grid-column: span 2"
              onclick={() => evaluateCalc(true)}
            >
              = Evaluate
            </button>
          </div>

          <div class="calc-tape">
            <div class="tape-head">
              <span>History Tape</span>
              {#if history.length > 0}
                <button type="button" onclick={() => (history = [])}>Clear</button>
              {/if}
            </div>
            {#each history as item}
              <button
                type="button"
                class="tape-item ark-mono"
                title="Click to copy result"
                onclick={() => {
                  void navigator.clipboard.writeText(item.out);
                  flashCopied("Copied result");
                }}
              >
                <span class="t-expr">{item.expr}</span>
                <strong class="t-out">= {item.out}</strong>
              </button>
            {/each}
          </div>
        </div>
      </div>
    {:else if activeApp === "units"}
      <div class="miniapp-window">
        <div class="pill-strip">
          {#each UNIT_PRESETS as cat}
            <button
              type="button"
              class={["cat-pill", activeUnitCat === cat.cat && "active"]}
              onclick={() => selectUnitCategory(cat.cat)}
            >
              {cat.cat}
            </button>
          {/each}
        </div>

        <div class="converter-stage">
          <div class="unit-box">
            <span class="box-lbl">From Value</span>
            <input
              type="number"
              step="any"
              bind:value={unitVal}
              oninput={runUnitConvert}
              class="big-num ark-mono"
            />
            <div class="unit-chips">
              {#each UNIT_PRESETS.find((c) => c.cat === activeUnitCat)?.units ?? [] as u}
                <button
                  type="button"
                  class={["u-chip ark-mono", fromUnit === u && "active"]}
                  onclick={() => {
                    fromUnit = u;
                    void runUnitConvert();
                  }}
                >
                  {u}
                </button>
              {/each}
            </div>
            <input
              bind:value={fromUnit}
              oninput={runUnitConvert}
              class="ark-mono"
              placeholder="Custom unit…"
            />
          </div>

          <button type="button" class="swap-btn" title="Swap From / To units" onclick={swapUnits}>
            ⇄
          </button>

          <div class="unit-box">
            <span class="box-lbl">Converted Output</span>
            <button
              type="button"
              class="result-display ark-mono"
              title="Click to copy converted value"
              onclick={() => {
                void navigator.clipboard.writeText(unitResult);
                flashCopied("Copied unit value");
              }}
            >
              {unitResult || "—"}
            </button>
            <div class="unit-chips">
              {#each UNIT_PRESETS.find((c) => c.cat === activeUnitCat)?.units ?? [] as u}
                <button
                  type="button"
                  class={["u-chip ark-mono", toUnit === u && "active"]}
                  onclick={() => {
                    toUnit = u;
                    void runUnitConvert();
                  }}
                >
                  {u}
                </button>
              {/each}
            </div>
            <input
              bind:value={toUnit}
              oninput={runUnitConvert}
              class="ark-mono"
              placeholder="Target unit…"
            />
          </div>
        </div>
      </div>
    {:else if activeApp === "cyber"}
      <div class="miniapp-window">
        <div class="pill-strip">
          {#each CYBER_OPS as op}
            <button
              type="button"
              class={["cat-pill", cyberOp === op.id && "active"]}
              onclick={() => {
                cyberOp = op.id;
                void runCyber();
              }}
            >
              {op.label}
            </button>
          {/each}
        </div>

        <div class="cyber-panes">
          <div class="cyber-col">
            <div class="col-head">
              <span>Input Payload ({cyberIn.length} chars)</span>
              <button
                type="button"
                class="ark-btn"
                style="font-size:11px;padding:2px 8px"
                onclick={() => {
                  cyberIn = "";
                  void runCyber();
                }}
              >
                Clear
              </button>
            </div>
            <textarea
              bind:value={cyberIn}
              oninput={runCyber}
              rows="6"
              class="ark-mono"
              placeholder="Paste text, JSON, hex, or Base64…"
            ></textarea>
          </div>

          <div class="cyber-col">
            <div class="col-head">
              <span>Transformed Output</span>
              <div style="display:flex;gap:5px">
                <button
                  type="button"
                  class="ark-btn"
                  style="font-size:11px;padding:2px 8px"
                  title="Send output back into input for chained operations"
                  onclick={() => {
                    cyberIn = cyberOut;
                    void runCyber();
                  }}
                >
                  ↑ Use as Input
                </button>
                <button
                  type="button"
                  class="ark-btn-primary"
                  style="font-size:11px;padding:2px 9px"
                  onclick={() => {
                    void navigator.clipboard.writeText(cyberOut);
                    flashCopied("Copied output");
                  }}
                >
                  Copy
                </button>
              </div>
            </div>
            <textarea readonly value={cyberOut} rows="6" class="ark-mono"></textarea>
          </div>
        </div>
      </div>
    {:else if activeApp === "radix"}
      <div class="miniapp-window">
        <div class="radix-grid">
          <label class="radix-row">
            <span class="r-tag ark-mono">DEC (10)</span>
            <input
              value={decInput}
              oninput={(e) => updateFromBase((e.currentTarget as HTMLInputElement).value, 10)}
              class="ark-mono"
            />
          </label>
          <label class="radix-row">
            <span class="r-tag ark-mono">HEX (16)</span>
            <input
              value={hexInput}
              oninput={(e) => updateFromBase((e.currentTarget as HTMLInputElement).value, 16)}
              class="ark-mono"
            />
          </label>
          <label class="radix-row">
            <span class="r-tag ark-mono">BIN (2)</span>
            <input
              value={binInput}
              oninput={(e) => updateFromBase((e.currentTarget as HTMLInputElement).value, 2)}
              class="ark-mono"
            />
          </label>
          <label class="radix-row">
            <span class="r-tag ark-mono">OCT (8)</span>
            <input
              value={octInput}
              oninput={(e) => updateFromBase((e.currentTarget as HTMLInputElement).value, 8)}
              class="ark-mono"
            />
          </label>
        </div>

        <div class="bit-bar">
          <span class="ark-mono" style="font-size:12px;color:var(--ark-ink-muted)">
            Bit Width: <b>{radixValue === 0n ? 1 : binInput.length} bits</b>
          </span>
          <div style="display:flex;gap:6px;flex-wrap:wrap">
            <button type="button" class="ark-btn ark-mono" onclick={() => syncRadixFromBigInt(radixValue << 1n)}>
              &lt;&lt; 1
            </button>
            <button type="button" class="ark-btn ark-mono" onclick={() => syncRadixFromBigInt(radixValue >> 1n)}>
              &gt;&gt; 1
            </button>
            <button type="button" class="ark-btn ark-mono" onclick={() => syncRadixFromBigInt(255n)}>
              0xFF
            </button>
            <button type="button" class="ark-btn ark-mono" onclick={() => syncRadixFromBigInt(65535n)}>
              0xFFFF
            </button>
          </div>
        </div>
        {#if radixErr}
          <small style="color:var(--ark-danger)">{radixErr}</small>
        {/if}
      </div>
    {:else}
      <div class="miniapp-window">
        <div class="ref-controls">
          <div class="pill-strip">
            {#each ["All", "Morse", "NATO", "SI", "Emergency"] as cat}
              <button
                type="button"
                class={["cat-pill", refCategory === cat && "active"]}
                onclick={() => (refCategory = cat)}
              >
                {cat}
              </button>
            {/each}
          </div>
          <input
            bind:value={refQuery}
            oninput={loadReference}
            placeholder="Filter keys, frequencies, Morse symbols, or NATO codewords…"
          />
        </div>

        <div class="ref-grid">
          {#each filteredRefItems as r}
            <button
              type="button"
              class="ref-card"
              title="Click to copy value"
              onclick={() => {
                void navigator.clipboard.writeText(`${r.key}: ${r.value}`);
                flashCopied(`Copied ${r.key}`);
              }}
            >
              <div class="ref-top">
                <strong>{r.key}</strong>
                <span class="ark-mono" style="font-size:10.5px;color:var(--ark-ink-muted)">
                  {r.category}
                </span>
              </div>
              <div class="ark-mono" style="font-size:13.5px;margin-top:3px">{r.value}</div>
              {#if r.notes}
                <div style="font-size:11.5px;color:var(--ark-ink-muted);margin-top:2px">
                  {r.notes}
                </div>
              {/if}
            </button>
          {/each}
        </div>
      </div>
    {/if}
  {/if}
</div>

<style>
  .toolbox-shell {
    height: 100%;
    overflow-y: auto;
    padding: 16px 18px;
    display: grid;
    gap: 14px;
    align-content: start;
  }
  .hub-header h2 {
    margin: 0;
    font-size: 18px;
    letter-spacing: -0.01em;
  }
  .hub-header p {
    margin: 4px 0 0;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
  }
  .apps-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(235px, 1fr));
    gap: 12px;
  }
  .app-card {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px;
    display: flex;
    flex-direction: column;
    gap: 12px;
    transition: border-color 0.14s ease, transform 0.14s ease;
  }
  .app-card:hover {
    border-color: var(--ark-line-strong);
    transform: translateY(-1px);
  }
  .app-card-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .app-icon-tile {
    width: 40px;
    height: 40px;
    border-radius: 10px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    display: grid;
    place-items: center;
  }
  .app-badge {
    font-size: 10px;
    padding: 2px 7px;
    border-radius: 99px;
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
  }
  .app-live-pill {
    font-size: 10px;
    font-weight: 700;
    padding: 2px 7px;
    border-radius: 99px;
    background: color-mix(in srgb, var(--ark-ok) 18%, transparent);
    color: var(--ark-ok);
    border: 1px solid color-mix(in srgb, var(--ark-ok) 40%, transparent);
  }
  .hub-controls {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
    align-items: center;
    margin-top: 8px;
  }
  .hub-search {
    min-width: 190px;
    flex: 1;
    max-width: 300px;
  }
  .hub-cats {
    display: flex;
    gap: 5px;
    flex-wrap: wrap;
  }
  .miniapp-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 13.5px;
    margin-left: 4px;
  }
  .embedded-miniapp {
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }
  .app-card-body {
    flex: 1;
  }
  .app-card-body strong {
    font-size: 14px;
    display: block;
  }
  .app-card-body p {
    margin: 4px 0 0;
    font-size: 12px;
    color: var(--ark-ink-muted);
    line-height: 1.45;
  }
  .app-card-actions {
    display: flex;
    gap: 6px;
  }
  .miniapp-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .bar-left,
  .bar-right {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }
  .cat-pill {
    padding: 4px 9px;
    font-size: 11.5px;
    border-radius: var(--ark-radius-sm);
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    color: var(--ark-ink-muted);
  }
  .cat-pill.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
  .copied-chip {
    font-size: 11.5px;
    padding: 3px 8px;
    border-radius: 99px;
    background: color-mix(in srgb, var(--ark-ok) 16%, var(--ark-bg-card));
    color: var(--ark-ok);
    font-weight: 600;
  }
  .miniapp-window {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px;
    display: grid;
    gap: 12px;
  }
  .calc-screen {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    padding: 10px 12px;
    display: grid;
    gap: 6px;
  }
  .calc-input {
    border: none;
    background: transparent;
    padding: 0;
    font-size: 16px;
    width: 100%;
    outline: none;
  }
  .calc-preview {
    font-size: 14px;
    font-weight: 650;
    color: var(--ark-accent);
    text-align: right;
  }
  .calc-layout {
    display: grid;
    grid-template-columns: minmax(220px, 1.15fr) minmax(180px, 0.85fr);
    gap: 12px;
  }
  @media (max-width: 640px) {
    .calc-layout {
      grid-template-columns: 1fr;
    }
  }
  .keypad {
    display: grid;
    grid-template-columns: repeat(5, 1fr);
    gap: 5px;
  }
  .key-btn {
    justify-content: center;
    padding: 8px 4px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12.5px;
    font-weight: 600;
  }
  .key-btn:hover {
    border-color: var(--ark-line-strong);
  }
  .eval-key {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
  }
  .calc-tape {
    display: flex;
    flex-direction: column;
    gap: 5px;
    max-height: 250px;
    overflow-y: auto;
  }
  .tape-head {
    display: flex;
    justify-content: space-between;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .tape-item {
    display: grid;
    text-align: left;
    padding: 6px 9px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-size: 12px;
  }
  .t-expr {
    color: var(--ark-ink-muted);
    font-size: 11px;
  }
  .pill-strip {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
  }
  .converter-stage {
    display: grid;
    grid-template-columns: 1fr auto 1fr;
    gap: 10px;
    align-items: center;
  }
  @media (max-width: 640px) {
    .converter-stage {
      grid-template-columns: 1fr;
    }
  }
  .unit-box {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 11px;
    display: grid;
    gap: 8px;
  }
  .box-lbl {
    font-size: 11px;
    color: var(--ark-ink-muted);
    text-transform: uppercase;
    letter-spacing: 0.04em;
  }
  .big-num,
  .result-display {
    font-size: 18px;
    font-weight: 650;
    padding: 8px 10px;
    border-radius: 6px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    text-align: left;
  }
  .unit-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
  }
  .u-chip {
    padding: 2px 7px;
    font-size: 11.5px;
    border: 1px solid var(--ark-line);
    border-radius: 5px;
  }
  .u-chip.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
  }
  .swap-btn {
    width: 36px;
    height: 36px;
    justify-content: center;
    border-radius: 50%;
    border: 1px solid var(--ark-line-strong);
    background: var(--ark-bg-card);
    font-size: 16px;
  }
  .cyber-panes {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: 10px;
  }
  .cyber-col {
    display: grid;
    gap: 6px;
  }
  .col-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .radix-grid {
    display: grid;
    gap: 8px;
  }
  .radix-row {
    display: grid;
    grid-template-columns: 88px 1fr;
    align-items: center;
    gap: 8px;
  }
  .r-tag {
    font-size: 12px;
    font-weight: 650;
    color: var(--ark-ink-muted);
  }
  .bit-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
  }
  .ref-controls {
    display: grid;
    gap: 8px;
  }
  .ref-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(205px, 1fr));
    gap: 8px;
  }
  .ref-card {
    display: block;
    text-align: left;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 9px 11px;
  }
  .ref-card:hover {
    border-color: var(--ark-line-strong);
  }
  .ref-top {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
  }
</style>
