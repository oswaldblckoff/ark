<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { EngineSnapshot, FusedSearchResult, HardwareTelemetry, ResourceMode } from "../lib/types";

  interface Props {
    snapshot: EngineSnapshot | null;
    hardware: HardwareTelemetry | null;
    onSetResourceMode: (mode: ResourceMode) => void;
  }

  let { snapshot, hardware, onSetResourceMode }: Props = $props();

  interface ConsoleLine {
    kind: "cmd" | "out" | "err";
    text: string;
  }

  let lines = $state<ConsoleLine[]>([
    { kind: "out", text: "ARK Operator Console v0.1 · Type 'help' for built-in commands." },
  ]);
  let input = $state("");
  let cmdHistory = $state<string[]>([]);
  let histPtr = $state(-1);

  function push(kind: ConsoleLine["kind"], text: string) {
    lines.push({ kind, text });
  }

  async function runCommand() {
    const raw = input.trim();
    if (!raw) return;
    push("cmd", `ark> ${raw}`);
    cmdHistory.push(raw);
    histPtr = cmdHistory.length;
    input = "";

    const [verb, ...rest] = raw.split(/\s+/);
    const argStr = rest.join(" ");
    const cmd = verb.toLowerCase();

    try {
      if (cmd === "help") {
        push(
          "out",
          [
            "Available commands:",
            "  status                Show ARK engine & resource governor snapshot",
            "  hw                    Display host RAM, disk, and CPU telemetry",
            "  search <query>        Run hybrid full-text RRF search",
            "  open <pkg> <entry>    Open document in reader tile",
            "  calc <expr>           Evaluate scientific expression (e.g. sin(pi/4)*2^8)",
            "  unit <v> <from> <to>  Convert physical units (e.g. unit 100 psi bar)",
            "  sha256 <text>         Compute SHA-256 hex digest",
            "  split <v|h>           Split active tile vertically or horizontally",
            "  ws <1..4>             Switch virtual desktop",
            "  theme <id>            parchment | graphite | oled | nord | gruvbox | catppuccin",
            "  profile <id>          everyday | operator",
            "  mode <id>             eco | balanced | performance",
            "  clear                 Clear terminal scrollback",
          ].join("\n"),
        );
      } else if (cmd === "clear") {
        lines = [];
      } else if (cmd === "status") {
        if (snapshot) {
          push(
            "out",
            `Engine v${snapshot.engine_version} | Mode: ${snapshot.resource_mode} | Motion: ${snapshot.motion_tier}\nPackages: ${snapshot.installed_package_count} | Docs: ${snapshot.catalog_document_count} | Graph: ${snapshot.graph_node_count} nodes, ${snapshot.graph_edge_count} edges | Cards: ${snapshot.flashcard_total_count}`,
          );
        }
      } else if (cmd === "hw") {
        if (hardware) {
          const ramGib = (hardware.available_ram_bytes / 1024 ** 3).toFixed(2);
          const diskGib = (hardware.free_disk_bytes / 1024 ** 3).toFixed(2);
          push("out", `CPU Cores: ${hardware.logical_cpu_cores} | Avail RAM: ${ramGib} GiB | Free Disk: ${diskGib} GiB`);
        }
      } else if (cmd === "calc" && argStr) {
        const res = await invoke<{ formatted: string; hex_int: string | null }>("eval_scientific_calc", {
          expression: argStr,
        });
        push("out", res.hex_int ? `${res.formatted} (${res.hex_int})` : res.formatted);
      } else if (cmd === "unit" && rest.length >= 3) {
        const res = await invoke<{ formatted: string }>("convert_units_tool", {
          value: Number(rest[0]),
          fromUnit: rest[1],
          toUnit: rest[2],
        });
        push("out", res.formatted);
      } else if (cmd === "sha256" && argStr) {
        const res = await invoke<{ result_text: string }>("execute_cyber_tool", {
          operation: { op: "sha256" },
          input: argStr,
        });
        push("out", res.result_text);
      } else if (cmd === "search" && argStr) {
        const hits = await invoke<FusedSearchResult[]>("search_knowledge", {
          queryText: argStr,
          mode: "hybrid",
          limit: 6,
        });
        if (!hits.length) {
          push("out", "0 matches.");
        } else {
          push(
            "out",
            hits
              .map((h, i) => `[${i + 1}] ${h.title}  (${h.package_id} :: ${h.entry_path})`)
              .join("\n"),
          );
        }
      } else if (cmd === "open" && rest.length >= 2) {
        workspaceStore.openDocument(rest[0], rest.slice(1).join(" "), undefined, "split");
        push("out", `Opened ${rest[0]} :: ${rest.slice(1).join(" ")} in split tile.`);
      } else if (cmd === "split") {
        workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, rest[0] === "h" ? "col" : "row");
      } else if (cmd === "ws" && rest[0]) {
        const idx = Number(rest[0]) - 1;
        workspaceStore.switchWorkspace(idx);
        push("out", `Switched to workspace [${idx + 1}].`);
      } else if (cmd === "theme" && rest[0]) {
        themeStore.setTheme(rest[0]);
        push("out", `Active theme: ${themeStore.activePalette.name}`);
      } else if (cmd === "profile" && (rest[0] === "everyday" || rest[0] === "operator")) {
        themeStore.setProfile(rest[0]);
        push("out", `Visual profile: ${rest[0]}`);
      } else if (cmd === "mode" && ["eco", "balanced", "performance"].includes(rest[0])) {
        onSetResourceMode(rest[0] as ResourceMode);
        push("out", `Resource governor mode: ${rest[0]}`);
      } else {
        push("err", `Unknown command '${cmd}'. Type 'help'.`);
      }
    } catch (err) {
      push("err", String(err));
    }
  }

  function onKey(e: KeyboardEvent) {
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
  <div class="scrollback">
    {#each lines as ln}
      <pre class="ln ln-{ln.kind}">{ln.text}</pre>
    {/each}
  </div>
  <div class="prompt-row">
    <span class="prompt-tag">ark&gt;</span>
    <input
      bind:value={input}
      onkeydown={onKey}
      placeholder="help | status | search <q> | calc <expr> | split v | theme nord…"
      spellcheck="false"
    />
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
  .scrollback {
    flex: 1;
    overflow-y: auto;
    padding: 14px 16px;
    display: grid;
    align-content: start;
    gap: 5px;
  }
  .ln {
    margin: 0;
    white-space: pre-wrap;
    word-break: break-word;
    line-height: 1.5;
  }
  .ln-cmd {
    color: var(--ark-accent);
    font-weight: 600;
  }
  .ln-out {
    color: var(--ark-ink);
  }
  .ln-err {
    color: var(--ark-danger);
  }
  .prompt-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 9px 14px;
    border-top: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }
  .prompt-tag {
    color: var(--ark-ink-muted);
    font-weight: 700;
  }
  .prompt-row input {
    flex: 1;
    border: 0;
    background: transparent;
    padding: 0;
    font-family: var(--ark-mono);
  }
</style>
