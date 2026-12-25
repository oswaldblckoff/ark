<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import type { MotionTier } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    motionTier: MotionTier;
  }

  let { motionTier }: Props = $props();

  let tab = $state<"calc" | "units" | "cyber" | "ref">("calc");

  // 1. Scientific Calculator
  let expr = $state("sin(pi / 4) * 2^10");
  let history = $state<{ expr: string; out: string }[]>([]);
  let calcErr = $state<string | null>(null);

  // 2. Physical Unit Converter
  let unitVal = $state(100);
  let fromUnit = $state("psi");
  let toUnit = $state("bar");
  let unitResult = $state("");

  // 3. CyberChef Offline Tools
  let cyberOp = $state("sha256");
  let cyberIn = $state("ARK Offline Knowledge Ecosystem");
  let cyberOut = $state("");

  // 4. Field Reference Tables
  let refQuery = $state("");
  let refItems = $state<{ category: string; key: string; value: string; notes: string }[]>([]);

  async function evaluateCalc() {
    if (!expr.trim()) return;
    calcErr = null;
    try {
      const res = await invoke<{ formatted: string; hex_int: string | null }>(
        "eval_scientific_calc",
        { expression: expr.trim() },
      );
      const out = res.hex_int ? `${res.formatted}  [${res.hex_int}]` : res.formatted;
      history = [{ expr: expr.trim(), out }, ...history.slice(0, 14)];
    } catch (err) {
      calcErr = String(err);
    }
  }

  async function runUnitConvert() {
    try {
      const res = await invoke<{ formatted: string; category: string }>("convert_units_tool", {
        value: Number(unitVal),
        fromUnit,
        toUnit,
      });
      unitResult = `${res.formatted} (${res.category})`;
    } catch (err) {
      unitResult = String(err);
    }
  }

  async function runCyber() {
    const opMap: Record<string, unknown> = {
      sha256: { op: "sha256" },
      fnv1a64: { op: "fnv1a64" },
      base64_encode: { op: "base64_encode" },
      base64_decode: { op: "base64_decode" },
      hex_encode: { op: "hex_encode" },
      hex_decode: { op: "hex_decode" },
      url_encode: { op: "url_encode" },
      url_decode: { op: "url_decode" },
      json_prettify: { op: "json_prettify" },
    };
    try {
      const res = await invoke<{ result_text: string }>("execute_cyber_tool", {
        operation: opMap[cyberOp],
        input: cyberIn,
      });
      cyberOut = res.result_text;
    } catch (err) {
      cyberOut = String(err);
    }
  }

  async function loadReference() {
    try {
      refItems = await invoke("lookup_quick_reference", { query: refQuery.trim() });
    } catch {}
  }

  $effect(() => {
    void evaluateCalc();
    void runUnitConvert();
    void runCyber();
    void loadReference();
  });
</script>

<div class="toolbox-page">
  <div class="tool-tabs">
    {#each [
      { id: "calc", label: "Scientific Calc", icon: "tool-calc" },
      { id: "units", label: "Unit Converter", icon: "tool-units" },
      { id: "cyber", label: "Cyber & Crypto", icon: "tool-cyber" },
      { id: "ref", label: "Field Reference", icon: "tool-reference" },
    ] as t}
      <button
        type="button"
        class={[tab === t.id && "active"]}
        onclick={() => (tab = t.id as typeof tab)}
      >
        <ArkIcon name={t.icon} size={16} {motionTier} />
        {t.label}
      </button>
    {/each}
  </div>

  {#if tab === "calc"}
    <section class="box">
      <div class="row">
        <input
          bind:value={expr}
          class="ark-mono"
          style="flex:1;font-size:15px"
          onkeydown={(e) => e.key === "Enter" && evaluateCalc()}
          placeholder="e.g. sin(pi/4)*2^10, sqrt(2), 0xFF00 / 16, ln(e^3)"
        />
        <button type="button" class="ark-btn-primary" onclick={evaluateCalc}>Evaluate</button>
      </div>
      {#if calcErr}
        <small style="color:var(--ark-danger)">{calcErr}</small>
      {/if}
      <div class="tape ark-mono">
        {#each history as item}
          <div class="tape-row">
            <span style="color:var(--ark-ink-muted)">{item.expr}</span>
            <button
              type="button"
              title="Copy result"
              onclick={() => navigator.clipboard.writeText(item.out)}
            >
              <b>= {item.out}</b>
              <ArkIcon name="ui-copy" size={13} {motionTier} />
            </button>
          </div>
        {/each}
      </div>
    </section>
  {:else if tab === "units"}
    <section class="box">
      <div class="row">
        <input type="number" step="any" bind:value={unitVal} oninput={runUnitConvert} style="width:140px" />
        <input bind:value={fromUnit} oninput={runUnitConvert} placeholder="From (psi, km, c, mib…)" style="width:150px" />
        <span>→</span>
        <input bind:value={toUnit} oninput={runUnitConvert} placeholder="To (bar, mi, f, gib…)" style="width:150px" />
        <button type="button" class="ark-btn-primary" onclick={runUnitConvert}>Convert</button>
      </div>
      <div class="big-out ark-mono">{unitResult}</div>
      <small style="color:var(--ark-ink-muted)">
        Supported units: m, km, cm, mm, in, ft, yd, mi, nmi · g, kg, lb, oz · c, f, k · pa, kpa, bar, psi, atm · j, kj, cal, kcal, wh, kwh · l, ml, gal · m/s, km/h, mph, kn · b, kib, mib, gib, tib
      </small>
    </section>
  {:else if tab === "cyber"}
    <section class="box">
      <div class="row">
        <select bind:value={cyberOp} onchange={runCyber}>
          <option value="sha256">SHA-256 Digest</option>
          <option value="fnv1a64">FNV-1a 64-bit Hash</option>
          <option value="base64_encode">Base64 Encode</option>
          <option value="base64_decode">Base64 Decode</option>
          <option value="hex_encode">Hex Encode</option>
          <option value="hex_decode">Hex Decode</option>
          <option value="url_encode">URL Percent-Encode</option>
          <option value="url_decode">URL Percent-Decode</option>
          <option value="json_prettify">JSON Validate &amp; Prettify</option>
        </select>
        <button
          type="button"
          class="ark-btn"
          onclick={() => navigator.clipboard.writeText(cyberOut)}
        >
          <ArkIcon name="ui-copy" size={14} {motionTier} />
          Copy Output
        </button>
      </div>
      <textarea bind:value={cyberIn} oninput={runCyber} rows="4" class="ark-mono" placeholder="Input payload…"></textarea>
      <textarea readonly value={cyberOut} rows="5" class="ark-mono" placeholder="Output…"></textarea>
    </section>
  {:else}
    <section class="box">
      <input
        bind:value={refQuery}
        oninput={loadReference}
        placeholder="Filter Morse code, NATO phonetic alphabet, SI prefixes, emergency radio frequencies…"
      />
      <div class="ref-grid">
        {#each refItems as r}
          <div class="ref-card">
            <div class="ref-top">
              <strong>{r.key}</strong>
              <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">{r.category}</span>
            </div>
            <div class="ark-mono" style="font-size:13.5px;margin-top:3px">{r.value}</div>
            {#if r.notes}
              <div style="font-size:11.5px;color:var(--ark-ink-muted);margin-top:2px">{r.notes}</div>
            {/if}
          </div>
        {/each}
      </div>
    </section>
  {/if}
</div>

<style>
  .toolbox-page {
    height: 100%;
    overflow-y: auto;
    padding: 16px 20px;
    display: grid;
    gap: 14px;
    align-content: start;
  }
  .tool-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .tool-tabs button {
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }
  .tool-tabs button.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
  .box {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px 16px;
    display: grid;
    gap: 10px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .tape {
    display: grid;
    gap: 5px;
  }
  .tape-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 6px 10px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .big-out {
    font-size: 20px;
    font-weight: 650;
    padding: 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .ref-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(210px, 1fr));
    gap: 8px;
  }
  .ref-card {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 9px 11px;
  }
  .ref-top {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
  }
</style>
