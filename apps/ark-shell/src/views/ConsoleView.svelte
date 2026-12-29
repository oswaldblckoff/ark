<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { BUILTIN_THEMES, themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    EngineSnapshot,
    FusedSearchResult,
    HardwareTelemetry,
    InstalledPackageRecord,
    MotionTier,
    ResourceMode,
    SavedNoteSummary,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    snapshot: EngineSnapshot | null;
    hardware: HardwareTelemetry | null;
    packages?: InstalledPackageRecord[];
    notes?: SavedNoteSummary[];
    motionTier?: MotionTier;
    onSetResourceMode: (mode: ResourceMode) => void;
  }

  let {
    snapshot,
    hardware,
    packages = [],
    notes = [],
    motionTier = "essential",
    onSetResourceMode,
  }: Props = $props();

  interface ConsoleEntry {
    kind: "cmd" | "out" | "err";
    text: string;
    elapsedMs?: number;
  }

  interface CmdSpec {
    cmd: string;
    usage: string;
    desc: string;
    args?: () => string[];
  }

  const COMMON_UNITS = ["psi", "bar", "kpa", "atm", "km", "mi", "m", "ft", "kg", "lb", "c", "f", "k", "mib", "gib", "kwh"];

  const SPECS: CmdSpec[] = [
    { cmd: "help", usage: "help", desc: "List all commands and argument syntax" },
    { cmd: "version", usage: "version", desc: "Show lockstep SemVer, commit SHA, and data schema contracts" },
    { cmd: "status", usage: "status", desc: "Engine governor, database, and motion telemetry" },
    { cmd: "hw", usage: "hw", desc: "Host CPU cores, free RAM, and disk space" },
    { cmd: "ls", usage: "ls [packages|notes]", desc: "List mounted archives or personal Vault notes", args: () => ["packages", "notes"] },
    { cmd: "search", usage: "search <query>", desc: "Hybrid RRF full-text search across all archives" },
    {
      cmd: "open",
      usage: "open <package_id> <entry_path>",
      desc: "Open a document in a split reader tile",
      args: () => packages.map((p) => p.id),
    },
    { cmd: "float", usage: "float <toolbox|atlas|vault|learn>", desc: "Launch a floating inner window", args: () => ["toolbox", "atlas", "vault", "learn", "console"] },
    { cmd: "calc", usage: "calc <expression>", desc: "Scientific math (e.g. sin(pi/4)*2^10, 0xFF/4)", args: () => ["sin(pi/4) * 2^10", "0xFF00 / 16", "sqrt(2) * 100"] },
    { cmd: "unit", usage: "unit <val> <from> <to>", desc: "Convert physical units (e.g. unit 150 psi bar)", args: () => COMMON_UNITS },
    { cmd: "sha256", usage: "sha256 <text>", desc: "Compute SHA-256 cryptographic hex digest" },
    { cmd: "split", usage: "split <v|h>", desc: "Split active tile vertically or horizontally", args: () => ["v", "h"] },
    { cmd: "ws", usage: "ws <1..4>", desc: "Switch virtual desktop [1..4]", args: () => ["1", "2", "3", "4"] },
    {
      cmd: "theme",
      usage: "theme <palette_id>",
      desc: "Switch UI theme live",
      args: () => BUILTIN_THEMES.map((t) => t.id),
    },
    { cmd: "profile", usage: "profile <everyday|operator>", desc: "Switch geometry & Waybar profile", args: () => ["everyday", "operator"] },
    { cmd: "mode", usage: "mode <eco|balanced|performance>", desc: "Switch resource governor & Lottie tier", args: () => ["eco", "balanced", "performance"] },
    { cmd: "clear", usage: "clear", desc: "Clear terminal scrollback" },
  ];

  let lines = $state<ConsoleEntry[]>([
    {
      kind: "out",
      text: "ARK Interactive Console · Type 'version', 'status', or press Tab for live autocomplete.",
    },
  ]);
  let input = $state("");
  let cmdHistory = $state<string[]>([]);
  let histPtr = $state(-1);
  let sugIndex = $state(0);
  let scrollEl = $state<HTMLDivElement | null>(null);

  interface SuggestionItem {
    insertText: string;
    label: string;
    detail: string;
  }

  const suggestions = $derived.by<SuggestionItem[]>(() => {
    const raw = input;
    if (!raw.trim()) return [];
    const hasSpace = /\s/.test(raw);

    if (!hasSpace) {
      const prefix = raw.trim().toLowerCase();
      return SPECS.filter((s) => s.cmd.startsWith(prefix)).map((s) => ({
        insertText: s.args ? `${s.cmd} ` : s.cmd,
        label: s.usage,
        detail: s.desc,
      }));
    }

    const parts = raw.split(/\s+/);
    const verb = parts[0].toLowerCase();
    const spec = SPECS.find((s) => s.cmd === verb);
    if (!spec) return [];

    const lastArg = parts[parts.length - 1].toLowerCase();
    const basePrefix = parts.slice(0, -1).join(" ") + " ";

    if (verb === "open" && parts.length === 3) {
      // Suggest note paths when user typed `open ark:pkg:user.vault <partial>`
      return notes
        .filter((n) => n.entry_path.toLowerCase().includes(lastArg))
        .slice(0, 7)
        .map((n) => ({
          insertText: `${basePrefix}${n.entry_path}`,
          label: n.entry_path,
          detail: n.title,
        }));
    }

    if (verb === "unit" && parts.length >= 3) {
      return COMMON_UNITS.filter((u) => u.startsWith(lastArg))
        .slice(0, 8)
        .map((u) => ({
          insertText: `${basePrefix}${u}${parts.length === 3 ? " " : ""}`,
          label: u,
          detail: spec.usage,
        }));
    }

    const argPool = spec.args ? spec.args() : [];
    return argPool
      .filter((a) => a.toLowerCase().includes(lastArg))
      .slice(0, 8)
      .map((a) => ({
        insertText: `${basePrefix}${a}`,
        label: `${verb} ${a}`,
        detail: spec.desc,
      }));
  });

  const activeSpecHint = $derived.by<CmdSpec | null>(() => {
    const first = input.trim().split(/\s+/)[0]?.toLowerCase();
    if (!first) return null;
    return SPECS.find((s) => s.cmd === first || s.cmd.startsWith(first)) ?? null;
  });

  function push(kind: ConsoleEntry["kind"], text: string, elapsedMs?: number) {
    lines.push({ kind, text, elapsedMs });
    queueMicrotask(() => {
      if (scrollEl) scrollEl.scrollTop = scrollEl.scrollHeight;
    });
  }

  function applySuggestion(item: SuggestionItem) {
    input = item.insertText;
    sugIndex = 0;
  }

  async function runCommand(overrideCmd?: string) {
    const raw = (overrideCmd ?? input).trim();
    if (!raw) return;
    const t0 = performance.now();
    push("cmd", `ark> ${raw}`);
    cmdHistory.push(raw);
    histPtr = cmdHistory.length;
    if (!overrideCmd) input = "";
    sugIndex = 0;

    const [verb, ...rest] = raw.split(/\s+/);
    const argStr = rest.join(" ");
    const cmd = verb.toLowerCase();

    try {
      if (cmd === "help") {
        push(
          "out",
          SPECS.map((s) => `  ${s.usage.padEnd(28)} ${s.desc}`).join("\n"),
          performance.now() - t0,
        );
      } else if (cmd === "clear") {
        lines = [];
      } else if (cmd === "version") {
        const ver = snapshot?.engine_version ?? "0.1.0";
        const sha = snapshot?.git_commit ?? "local";
        const ch = snapshot?.build_channel ?? "dev";
        const c = snapshot?.contracts;
        push(
          "out",
          `ARK v${ver} (${ch} · commit ${sha}) — 14 workspace crates lockstep\n  Schemas: workspace=v${c?.workspace_schema_version ?? 1} | vault_db=v${c?.vault_sqlite_schema_version ?? 1} | learn_db=v${c?.learn_sqlite_schema_version ?? 1} | porter=v${c?.porter_bundle_schema_version ?? 1} | catalog=v${c?.catalog_feed_schema_version ?? 1} | arkmicro=v${c?.micro_format_version ?? 1}`,
          performance.now() - t0,
        );
      } else if (cmd === "status") {
        if (snapshot) {
          push(
            "out",
            `✓ Engine v${snapshot.engine_version} | Mode: ${snapshot.resource_mode} | Motion: ${snapshot.motion_tier}\n  Archives: ${snapshot.installed_package_count} | Indexed Docs: ${snapshot.catalog_document_count} | Graph: ${snapshot.graph_node_count} nodes, ${snapshot.graph_edge_count} edges | Flashcards: ${snapshot.flashcard_total_count}`,
            performance.now() - t0,
          );
        }
      } else if (cmd === "hw") {
        if (hardware) {
          const ramGib = (hardware.available_ram_bytes / 1024 ** 3).toFixed(2);
          const diskGib = (hardware.free_disk_bytes / 1024 ** 3).toFixed(2);
          push(
            "out",
            `CPU Logical Cores: ${hardware.logical_cpu_cores} | Available RAM: ${ramGib} GiB | Free Disk: ${diskGib} GiB`,
            performance.now() - t0,
          );
        }
      } else if (cmd === "ls") {
        if (rest[0] === "notes") {
          push(
            "out",
            notes.length
              ? notes.map((n) => `  ${n.entry_path.padEnd(30)} "${n.title}"`).join("\n")
              : "  (no notes in Vault)",
            performance.now() - t0,
          );
        } else {
          push(
            "out",
            packages.length
              ? packages.map((p) => `  ${p.id.padEnd(30)} [${p.format}] ${p.display_name}`).join("\n")
              : "  (no packages mounted)",
            performance.now() - t0,
          );
        }
      } else if (cmd === "float") {
        const target = (rest[0] || "toolbox") as "toolbox" | "atlas" | "vault" | "learn" | "console";
        workspaceStore.openView(target, { inFloating: true });
        push("out", `✓ Launched floating inner window '${target}'.`, performance.now() - t0);
      } else if (cmd === "calc" && argStr) {
        const res = await invoke<{ formatted: string; hex_int: string | null }>("eval_scientific_calc", {
          expression: argStr,
        });
        push(
          "out",
          `= ${res.formatted}${res.hex_int ? `  (${res.hex_int})` : ""}`,
          performance.now() - t0,
        );
      } else if (cmd === "unit" && rest.length >= 3) {
        const res = await invoke<{ formatted: string }>("convert_units_tool", {
          value: Number(rest[0]),
          fromUnit: rest[1],
          toUnit: rest[2],
        });
        push("out", `= ${res.formatted}`, performance.now() - t0);
      } else if (cmd === "sha256" && argStr) {
        const res = await invoke<{ result_text: string }>("execute_cyber_tool", {
          operation: { op: "sha256" },
          input: argStr,
        });
        push("out", res.result_text, performance.now() - t0);
      } else if (cmd === "search" && argStr) {
        const hits = await invoke<FusedSearchResult[]>("search_knowledge", {
          text: argStr,
          mode: "hybrid",
          limit: 8,
        });
        push(
          "out",
          hits.length
            ? hits
                .map(
                  (h, i) =>
                    `  [${i + 1}] ${h.title}  (${h.package_id.replace("ark:pkg:", "")})\n      → open ${h.package_id} ${h.entry_path}`,
                )
                .join("\n")
            : `0 matches for "${argStr}".`,
          performance.now() - t0,
        );
      } else if (cmd === "open" && rest.length >= 2) {
        workspaceStore.openDocument(rest[0], rest.slice(1).join(" "), undefined, "split");
        push("out", `✓ Opened ${rest[0]} :: ${rest.slice(1).join(" ")}`, performance.now() - t0);
      } else if (cmd === "split") {
        workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, rest[0] === "h" ? "col" : "row");
        push("out", `✓ Split active tile (${rest[0] === "h" ? "horizontal" : "vertical"}).`, performance.now() - t0);
      } else if (cmd === "ws" && rest[0]) {
        const idx = Number(rest[0]) - 1;
        workspaceStore.switchWorkspace(idx);
        push("out", `✓ Switched to workspace [${idx + 1}].`, performance.now() - t0);
      } else if (cmd === "theme" && rest[0]) {
        themeStore.setTheme(rest[0]);
        push("out", `✓ Active theme → ${themeStore.activePalette.name}`, performance.now() - t0);
      } else if (cmd === "profile" && (rest[0] === "everyday" || rest[0] === "operator")) {
        themeStore.setProfile(rest[0]);
        push("out", `✓ Visual profile → ${rest[0]}`, performance.now() - t0);
      } else if (cmd === "mode" && ["eco", "balanced", "performance"].includes(rest[0])) {
        onSetResourceMode(rest[0] as ResourceMode);
        push("out", `✓ Resource governor → ${rest[0]}`, performance.now() - t0);
      } else {
        push("err", `Unknown or incomplete command '${raw}'. Type 'help' or press Tab for suggestions.`);
      }
    } catch (err) {
      push("err", String(err));
    }
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Tab") {
      e.preventDefault();
      if (suggestions.length > 0) {
        applySuggestion(suggestions[sugIndex % suggestions.length]);
      }
      return;
    }
    if (e.key === "ArrowDown" && suggestions.length > 0) {
      e.preventDefault();
      sugIndex = (sugIndex + 1) % suggestions.length;
      return;
    }
    if (e.key === "ArrowUp" && suggestions.length > 0 && input.trim().length > 0) {
      e.preventDefault();
      sugIndex = (sugIndex - 1 + suggestions.length) % suggestions.length;
      return;
    }
    if (e.key === "Enter") {
      void runCommand();
    } else if (e.key === "ArrowUp" && cmdHistory.length > 0) {
      e.preventDefault();
      histPtr = Math.max(0, histPtr - 1);
      input = cmdHistory[histPtr] ?? "";
    } else if (e.key === "ArrowDown" && cmdHistory.length > 0) {
      e.preventDefault();
      histPtr = Math.min(cmdHistory.length, histPtr + 1);
      input = cmdHistory[histPtr] ?? "";
    }
  }
</script>

<div class="console ark-mono">
  <div class="quick-chips">
    {#each ["version", "status", "hw", "ls packages", "ls notes", "float toolbox", "help"] as chip}
      <button type="button" class="chip" onclick={() => void runCommand(chip)}>
        {chip}
      </button>
    {/each}
  </div>

  <div bind:this={scrollEl} class="scrollback">
    {#each lines as ln}
      <div class="ln-wrap">
        <pre class="ln ln-{ln.kind}">{ln.text}</pre>
        {#if ln.elapsedMs !== undefined}
          <span class="timing">{ln.elapsedMs.toFixed(1)} ms</span>
        {/if}
      </div>
    {/each}
  </div>

  <div class="input-dock">
    {#if suggestions.length > 0}
      <div class="ac-popup">
        <div class="ac-head">
          <span>Suggestions (Tab to complete · ↑↓ to select)</span>
          {#if activeSpecHint}
            <span>Syntax: <b>{activeSpecHint.usage}</b></span>
          {/if}
        </div>
        {#each suggestions as sug, idx}
          <button
            type="button"
            class={["ac-row", idx === sugIndex % suggestions.length && "selected"]}
            onclick={() => applySuggestion(sug)}
          >
            <strong>{sug.label}</strong>
            <span>{sug.detail}</span>
          </button>
        {/each}
      </div>
    {:else if activeSpecHint}
      <div class="syntax-hint">
        Syntax: <b>{activeSpecHint.usage}</b> — {activeSpecHint.desc}
      </div>
    {/if}

    <div class="prompt-row">
      <span class="prompt-tag">ark&gt;</span>
      <input
        bind:value={input}
        oninput={() => (sugIndex = 0)}
        onkeydown={onKey}
        placeholder="Type command (Tab for autocomplete): status, ls, search, calc, unit, theme, float…"
        spellcheck="false"
      />
      <button type="button" class="run-btn" title="Execute (Enter)" onclick={() => void runCommand()}>
        <ArkIcon name="act-play" size={13} {motionTier} />
      </button>
    </div>
  </div>
</div>

<style>
  .console {
    height: 100%;
    display: flex;
    flex-direction: column;
    background: var(--ark-bg-card);
    font-size: 12.5px;
  }
  .quick-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    padding: 7px 12px;
    border-bottom: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }
  .chip {
    font-size: 11px;
    padding: 2px 8px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    border-radius: 99px;
    color: var(--ark-ink-muted);
  }
  .chip:hover {
    color: var(--ark-ink);
    border-color: var(--ark-line-strong);
  }
  .scrollback {
    flex: 1;
    overflow-y: auto;
    padding: 12px 15px;
    display: grid;
    align-content: start;
    gap: 6px;
  }
  .ln-wrap {
    display: flex;
    justify-content: space-between;
    align-items: flex-start;
    gap: 10px;
  }
  .ln {
    margin: 0;
    white-space: pre-wrap;
    word-break: break-word;
    line-height: 1.5;
    flex: 1;
  }
  .ln-cmd {
    color: var(--ark-accent);
    font-weight: 650;
  }
  .ln-out {
    color: var(--ark-ink);
  }
  .ln-err {
    color: var(--ark-danger);
  }
  .timing {
    font-size: 10.5px;
    color: var(--ark-ok);
    opacity: 0.85;
    flex-shrink: 0;
  }
  .input-dock {
    position: relative;
    border-top: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }
  .ac-popup {
    position: absolute;
    left: 10px;
    right: 10px;
    bottom: calc(100% + 6px);
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    box-shadow: 0 14px 34px rgba(0, 0, 0, 0.28);
    padding: 5px;
    display: grid;
    gap: 2px;
    z-index: 30;
  }
  .ac-head {
    display: flex;
    justify-content: space-between;
    font-size: 10.5px;
    color: var(--ark-ink-muted);
    padding: 3px 8px;
  }
  .ac-row {
    width: 100%;
    justify-content: space-between;
    padding: 5px 8px;
    font-size: 12px;
    text-align: left;
  }
  .ac-row span {
    font-size: 11px;
    color: var(--ark-ink-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 55%;
  }
  .ac-row.selected {
    background: color-mix(in srgb, var(--ark-accent) 14%, transparent);
  }
  .syntax-hint {
    padding: 4px 14px;
    font-size: 11px;
    color: var(--ark-ink-muted);
    border-bottom: 1px solid var(--ark-line);
  }
  .prompt-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 8px 12px;
  }
  .prompt-tag {
    color: var(--ark-accent);
    font-weight: 700;
  }
  .prompt-row input {
    flex: 1;
    border: 0;
    background: transparent;
    padding: 0;
    font-family: var(--ark-mono);
  }
  .run-btn {
    padding: 4px 7px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
  }
</style>
