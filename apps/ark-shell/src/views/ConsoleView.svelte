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
    RandomArticleHit,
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

  const HISTORY_KEY = "ark.console.history.v1";

  interface ConsoleAction {
    label: string;
    run: () => void;
  }

  interface ConsoleEntry {
    kind: "cmd" | "out" | "err" | "ok";
    text: string;
    rawCmd?: string;
    elapsedMs?: number;
    actions?: ConsoleAction[];
  }

  interface CmdSpec {
    cmd: string;
    usage: string;
    desc: string;
    args?: () => string[];
  }

  const COMMON_UNITS = [
    "psi",
    "bar",
    "kpa",
    "atm",
    "km",
    "mi",
    "m",
    "ft",
    "kg",
    "lb",
    "c",
    "f",
    "k",
    "mib",
    "gib",
    "kwh",
  ];

  const SPECS: CmdSpec[] = [
    { cmd: "help", usage: "help", desc: "List all commands and argument syntax" },
    {
      cmd: "version",
      usage: "version",
      desc: "Show lockstep SemVer, commit SHA, and data schema contracts",
    },
    {
      cmd: "status",
      usage: "status",
      desc: "Engine governor, database, and motion telemetry",
    },
    { cmd: "hw", usage: "hw", desc: "Host CPU cores, free RAM, and disk space" },
    {
      cmd: "ls",
      usage: "ls [packages|notes]",
      desc: "List mounted archives or personal Vault notes",
      args: () => ["packages", "notes"],
    },
    {
      cmd: "search",
      usage: "search <query>",
      desc: "Hybrid RRF full-text search across all archives (clickable results)",
    },
    {
      cmd: "random",
      usage: "random [package_id]",
      desc: "Open a random readable article from your offline library",
      args: () => packages.map((p) => p.id),
    },
    {
      cmd: "capture",
      usage: "capture <text>",
      desc: "Append a quick timestamped thought to today's Daily Log",
    },
    {
      cmd: "open",
      usage: "open <package_id> <entry_path>",
      desc: "Open a document in a split reader tile",
      args: () => packages.map((p) => p.id),
    },
    {
      cmd: "float",
      usage: "float <toolbox|atlas|vault|learn>",
      desc: "Launch a floating inner window",
      args: () => ["toolbox", "atlas", "vault", "learn", "console"],
    },
    {
      cmd: "calc",
      usage: "calc <expression>",
      desc: "Scientific math (e.g. sin(pi/4)*2^10, 0xFF/4)",
      args: () => ["sin(pi/4) * 2^10", "0xFF00 / 16", "sqrt(2) * 100"],
    },
    {
      cmd: "unit",
      usage: "unit <val> <from> <to>",
      desc: "Convert physical units (e.g. unit 150 psi bar)",
      args: () => COMMON_UNITS,
    },
    {
      cmd: "sha256",
      usage: "sha256 <text>",
      desc: "Compute SHA-256 cryptographic hex digest",
    },
    {
      cmd: "split",
      usage: "split <v|h>",
      desc: "Split active tile vertically or horizontally",
      args: () => ["v", "h"],
    },
    {
      cmd: "layout",
      usage: "layout <auto|desktop|mobile>",
      desc: "Switch responsive layout form factor",
      args: () => ["auto", "desktop", "mobile"],
    },
    {
      cmd: "ws",
      usage: "ws <1..4>",
      desc: "Switch virtual desktop [1..4]",
      args: () => ["1", "2", "3", "4"],
    },
    {
      cmd: "theme",
      usage: "theme <palette_id>",
      desc: "Switch UI theme live",
      args: () => BUILTIN_THEMES.map((t) => t.id),
    },
    {
      cmd: "profile",
      usage: "profile <everyday|operator>",
      desc: "Switch geometry & Waybar profile",
      args: () => ["everyday", "operator"],
    },
    {
      cmd: "mode",
      usage: "mode <eco|balanced|performance>",
      desc: "Switch resource governor & Lottie tier",
      args: () => ["eco", "balanced", "performance"],
    },
    { cmd: "tray", usage: "tray", desc: "Hide ARK window to the OS system tray" },
    { cmd: "print", usage: "print", desc: "Open print / save-to-PDF dialog" },
    { cmd: "clear", usage: "clear", desc: "Clear terminal scrollback (Ctrl+L)" },
  ];

  const KNOWN_VERBS = new Set(SPECS.map((s) => s.cmd));
  const ENUM_TOKENS = new Set([
    "packages",
    "notes",
    "toolbox",
    "atlas",
    "vault",
    "learn",
    "console",
    "v",
    "h",
    "auto",
    "desktop",
    "mobile",
    "everyday",
    "operator",
    "eco",
    "balanced",
    "performance",
    ...BUILTIN_THEMES.map((t) => t.id),
    ...COMMON_UNITS,
  ]);

  function loadHistory(): string[] {
    try {
      const raw = localStorage.getItem(HISTORY_KEY);
      if (!raw) return [];
      const parsed = JSON.parse(raw) as unknown;
      if (!Array.isArray(parsed)) return [];
      return parsed.filter((x): x is string => typeof x === "string").slice(-50);
    } catch {
      return [];
    }
  }

  function escapeHtml(raw: string): string {
    return raw
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  /** Safely tokenizes a command string into escaped HTML spans for live & scrollback highlighting. */
  function highlightCommandHtml(raw: string): string {
    if (!raw) return "";
    const parts = raw.match(/"[^"]*"|'[^']*'|\s+|\S+/g) ?? [];
    let seenVerb = false;
    return parts
      .map((tok) => {
        if (/^\s+$/.test(tok)) return tok;
        const safe = escapeHtml(tok);
        if (!seenVerb) {
          seenVerb = true;
          const lower = tok.toLowerCase();
          return KNOWN_VERBS.has(lower)
            ? `<span class="tok-verb">${safe}</span>`
            : `<span class="tok-verb-err">${safe}</span>`;
        }
        if ((tok.startsWith('"') && tok.endsWith('"')) || (tok.startsWith("'") && tok.endsWith("'"))) {
          return `<span class="tok-str">${safe}</span>`;
        }
        if (tok.startsWith("ark:pkg:") || tok.startsWith("notes/") || tok.startsWith("clips/")) {
          return `<span class="tok-pkg">${safe}</span>`;
        }
        if (tok.startsWith("--") || /^[-+]?(?:\d+(?:\.\d+)?|0[xbo][0-9a-f]+)$/i.test(tok)) {
          return `<span class="tok-num">${safe}</span>`;
        }
        if (ENUM_TOKENS.has(tok.toLowerCase())) {
          return `<span class="tok-enum">${safe}</span>`;
        }
        return `<span class="tok-arg">${safe}</span>`;
      })
      .join("");
  }

  let lines = $state<ConsoleEntry[]>([
    {
      kind: "out",
      text: "ARK Interactive Console · Type 'help', 'random', 'capture <note>', or press Tab for autocomplete (Ctrl+L clears).",
    },
  ]);
  const initialHistory = loadHistory();
  let input = $state("");
  let cmdHistory = $state<string[]>(initialHistory);
  let histPtr = $state(initialHistory.length);
  let sugIndex = $state(0);
  let hideSuggestions = $state(false);
  let scrollEl = $state<HTMLDivElement | null>(null);
  let inputEl = $state<HTMLInputElement | null>(null);
  let copyToast = $state(false);

  const highlightedPromptHtml = $derived(highlightCommandHtml(input));

  interface SuggestionItem {
    insertText: string;
    label: string;
    detail: string;
  }

  const suggestions = $derived.by<SuggestionItem[]>(() => {
    if (hideSuggestions) return [];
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

  function push(entry: ConsoleEntry) {
    lines.push(entry);
    queueMicrotask(() => {
      if (scrollEl) scrollEl.scrollTop = scrollEl.scrollHeight;
    });
  }

  function applySuggestion(item: SuggestionItem) {
    input = item.insertText;
    sugIndex = 0;
    hideSuggestions = false;
    inputEl?.focus();
  }

  async function copyLog() {
    const text = lines
      .map((l) => (l.rawCmd ? `ark> ${l.rawCmd}` : l.text))
      .join("\n");
    await navigator.clipboard.writeText(text).catch(() => {});
    copyToast = true;
    setTimeout(() => {
      copyToast = false;
    }, 1400);
  }

  async function runCommand(overrideCmd?: string) {
    const raw = (overrideCmd ?? input).trim();
    if (!raw) return;
    const t0 = performance.now();
    push({ kind: "cmd", text: raw, rawCmd: raw });

    if (cmdHistory[cmdHistory.length - 1] !== raw) {
      cmdHistory = [...cmdHistory, raw].slice(-50);
      try {
        localStorage.setItem(HISTORY_KEY, JSON.stringify(cmdHistory));
      } catch {}
    }
    histPtr = cmdHistory.length;
    if (!overrideCmd) input = "";
    sugIndex = 0;
    hideSuggestions = false;

    const [verb, ...rest] = raw.split(/\s+/);
    const argStr = rest.join(" ");
    const cmd = verb.toLowerCase();

    try {
      if (cmd === "help") {
        push({
          kind: "out",
          text: SPECS.map((s) => `  ${s.usage.padEnd(32)} ${s.desc}`).join("\n"),
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "clear") {
        lines = [];
      } else if (cmd === "version") {
        const ver = snapshot?.engine_version ?? "0.2.1";
        const sha = snapshot?.git_commit ?? "local";
        const ch = snapshot?.build_channel ?? "dev";
        const c = snapshot?.contracts;
        push({
          kind: "ok",
          text: `ARK v${ver} (${ch} · commit ${sha}) — 14 workspace crates lockstep\n  Schemas: workspace=v${c?.workspace_schema_version ?? 1} | vault_db=v${c?.vault_sqlite_schema_version ?? 1} | learn_db=v${c?.learn_sqlite_schema_version ?? 1} | porter=v${c?.porter_bundle_schema_version ?? 1} | catalog=v${c?.catalog_feed_schema_version ?? 1} | arkmicro=v${c?.micro_format_version ?? 1}`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "status") {
        if (snapshot) {
          push({
            kind: "ok",
            text: `✓ Engine v${snapshot.engine_version} | Mode: ${snapshot.resource_mode} | Motion: ${snapshot.motion_tier}\n  Archives: ${snapshot.installed_package_count} | Indexed Docs: ${snapshot.catalog_document_count} | Graph: ${snapshot.graph_node_count} nodes, ${snapshot.graph_edge_count} edges | Flashcards: ${snapshot.flashcard_total_count}`,
            elapsedMs: performance.now() - t0,
          });
        }
      } else if (cmd === "hw") {
        if (hardware) {
          const ramGib = (hardware.available_ram_bytes / 1024 ** 3).toFixed(2);
          const diskGib = (hardware.free_disk_bytes / 1024 ** 3).toFixed(2);
          push({
            kind: "out",
            text: `CPU Logical Cores: ${hardware.logical_cpu_cores} | Available RAM: ${ramGib} GiB | Free Disk: ${diskGib} GiB`,
            elapsedMs: performance.now() - t0,
          });
        }
      } else if (cmd === "ls") {
        if (rest[0] === "notes") {
          if (notes.length === 0) {
            push({ kind: "out", text: "  (no notes in Vault)", elapsedMs: performance.now() - t0 });
          } else {
            push({
              kind: "out",
              text: `Notes in Vault (${notes.length}) — click any chip below to open:`,
              elapsedMs: performance.now() - t0,
              actions: notes.slice(0, 12).map((n) => ({
                label: n.title,
                run: () => workspaceStore.openView("vault", { notePath: n.entry_path }),
              })),
            });
          }
        } else {
          push({
            kind: "out",
            text: packages.length
              ? packages
                  .map((p) => `  ${p.id.padEnd(32)} [${p.format}] ${p.display_name}`)
                  .join("\n")
              : "  (no packages mounted)",
            elapsedMs: performance.now() - t0,
          });
        }
      } else if (cmd === "random") {
        const hit = await invoke<RandomArticleHit>("pick_random_article_cmd", {
          packageId: rest[0] || null,
        });
        workspaceStore.openDocument(
          hit.package_id,
          hit.entry_path,
          hit.title,
          themeStore.isMobile ? "current" : "split",
        );
        push({
          kind: "ok",
          text: `✓ Opened random article: "${hit.title}" (${hit.source_title})`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "capture" && argStr) {
        const saved = await invoke<SavedNoteSummary>("quick_capture_vault_note", {
          destination: "daily",
          markdownText: argStr,
          customTitle: null,
        });
        push({
          kind: "ok",
          text: `✓ Captured to Daily Log (${saved.entry_path})`,
          elapsedMs: performance.now() - t0,
          actions: [
            {
              label: `Open ${saved.title}`,
              run: () => workspaceStore.openView("vault", { notePath: saved.entry_path }),
            },
          ],
        });
      } else if (cmd === "float") {
        const target = (rest[0] || "toolbox") as
          | "toolbox"
          | "atlas"
          | "vault"
          | "learn"
          | "console";
        workspaceStore.openView(target, { inFloating: true });
        push({
          kind: "ok",
          text: `✓ Launched floating inner window '${target}'.`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "calc" && argStr) {
        const res = await invoke<{ formatted: string; hex_int: string | null }>(
          "eval_scientific_calc",
          { expression: argStr },
        );
        push({
          kind: "ok",
          text: `= ${res.formatted}${res.hex_int ? `  (${res.hex_int})` : ""}`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "unit" && rest.length >= 3) {
        const res = await invoke<{ formatted: string }>("convert_units_tool", {
          value: Number(rest[0]),
          fromUnit: rest[1],
          toUnit: rest[2],
        });
        push({
          kind: "ok",
          text: `= ${res.formatted}`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "sha256" && argStr) {
        const res = await invoke<{ result_text: string }>("execute_cyber_tool", {
          operation: { op: "sha256" },
          input: argStr,
        });
        push({ kind: "out", text: res.result_text, elapsedMs: performance.now() - t0 });
      } else if (cmd === "search" && argStr) {
        const hits = await invoke<FusedSearchResult[]>("search_knowledge", {
          text: argStr,
          mode: "hybrid",
          limit: 8,
        });
        if (hits.length === 0) {
          push({
            kind: "out",
            text: `0 matches for "${argStr}".`,
            elapsedMs: performance.now() - t0,
          });
        } else {
          push({
            kind: "out",
            text: `Found ${hits.length} result(s) for "${argStr}" — click to open:`,
            elapsedMs: performance.now() - t0,
            actions: hits.map((h) => ({
              label: `${h.title} (${h.package_id.replace("ark:pkg:", "")})`,
              run: () =>
                workspaceStore.openDocument(
                  h.package_id,
                  h.entry_path,
                  h.title,
                  themeStore.isMobile ? "current" : "split",
                ),
            })),
          });
        }
      } else if (cmd === "open" && rest.length >= 2) {
        workspaceStore.openDocument(rest[0], rest.slice(1).join(" "), undefined, "split");
        push({
          kind: "ok",
          text: `✓ Opened ${rest[0]} :: ${rest.slice(1).join(" ")}`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "split") {
        workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, rest[0] === "h" ? "col" : "row");
        push({
          kind: "ok",
          text: `✓ Split active tile (${rest[0] === "h" ? "horizontal" : "vertical"}).`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "layout" && ["auto", "desktop", "mobile"].includes(rest[0])) {
        themeStore.setLayoutMode(rest[0] as "auto" | "desktop" | "mobile");
        push({
          kind: "ok",
          text: `✓ Layout form factor → ${rest[0]}`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "ws" && rest[0]) {
        const idx = Number(rest[0]) - 1;
        workspaceStore.switchWorkspace(idx);
        push({
          kind: "ok",
          text: `✓ Switched to workspace [${idx + 1}].`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "theme" && rest[0]) {
        themeStore.setTheme(rest[0]);
        push({
          kind: "ok",
          text: `✓ Active theme → ${themeStore.activePalette.name}`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "profile" && (rest[0] === "everyday" || rest[0] === "operator")) {
        themeStore.setProfile(rest[0]);
        push({
          kind: "ok",
          text: `✓ Visual profile → ${rest[0]}`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "mode" && ["eco", "balanced", "performance"].includes(rest[0])) {
        onSetResourceMode(rest[0] as ResourceMode);
        push({
          kind: "ok",
          text: `✓ Resource governor → ${rest[0]}`,
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "tray") {
        await invoke("hide_to_system_tray").catch(() => {});
        push({
          kind: "ok",
          text: "✓ Hidden ARK window to OS system tray.",
          elapsedMs: performance.now() - t0,
        });
      } else if (cmd === "print") {
        window.print();
        push({
          kind: "ok",
          text: "✓ Opened print / Save-to-PDF dialog.",
          elapsedMs: performance.now() - t0,
        });
      } else {
        push({
          kind: "err",
          text: `Unknown or incomplete command '${raw}'. Type 'help' or press Tab for suggestions.`,
        });
      }
    } catch (err) {
      push({ kind: "err", text: String(err) });
    }
  }

  function onKey(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "l") {
      e.preventDefault();
      lines = [];
      return;
    }
    if (e.key === "Escape") {
      if (suggestions.length > 0) {
        e.preventDefault();
        hideSuggestions = true;
      }
      return;
    }
    if (e.key === "Tab") {
      e.preventDefault();
      if (suggestions.length > 0) {
        applySuggestion(suggestions[sugIndex % suggestions.length]);
      } else {
        hideSuggestions = false;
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
      hideSuggestions = true;
    } else if (e.key === "ArrowDown" && cmdHistory.length > 0) {
      e.preventDefault();
      histPtr = Math.min(cmdHistory.length, histPtr + 1);
      input = cmdHistory[histPtr] ?? "";
      hideSuggestions = true;
    }
  }
</script>

<div class="console ark-mono">
  <header class="tui-bar">
    <div class="tui-title">
      <ArkIcon name="tool-cyber" size={14} {motionTier} />
      <strong>ARK Console</strong>
      <span class="tui-pill">v{snapshot?.engine_version ?? "0.2.1"}</span>
      <span class="tui-pill">{snapshot?.resource_mode ?? "balanced"}</span>
    </div>
    <div class="tui-actions">
      <button type="button" class="tui-btn" onclick={() => void copyLog()}>
        <ArkIcon name="ui-copy" size={12} motionTier="off" />
        {copyToast ? "Copied!" : "Copy Log"}
      </button>
      <button type="button" class="tui-btn" title="Ctrl+L" onclick={() => (lines = [])}>
        Clear
      </button>
    </div>
  </header>

  <div class="quick-chips">
    {#each ["status", "random", "version", "hw", "ls packages", "ls notes", "help"] as chip}
      <button type="button" class="chip" onclick={() => void runCommand(chip)}>
        {chip}
      </button>
    {/each}
  </div>

  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div bind:this={scrollEl} class="scrollback" onclick={() => inputEl?.focus()}>
    {#each lines as ln}
      <div class="ln-block">
        <div class="ln-wrap">
          {#if ln.kind === "cmd" && ln.rawCmd}
            <div class="ln ln-cmd">
              <span class="prompt-inline">ark&gt;</span>
              <span>{@html highlightCommandHtml(ln.rawCmd)}</span>
            </div>
          {:else}
            <pre class="ln ln-{ln.kind}">{ln.text}</pre>
          {/if}
          {#if ln.elapsedMs !== undefined}
            <span class="timing">{ln.elapsedMs.toFixed(1)} ms</span>
          {/if}
        </div>
        {#if ln.actions && ln.actions.length > 0}
          <div class="ln-actions">
            {#each ln.actions as act}
              <button
                type="button"
                class="res-chip"
                onclick={(e) => {
                  e.stopPropagation();
                  act.run();
                }}
              >
                ↗ {act.label}
              </button>
            {/each}
          </div>
        {/if}
      </div>
    {/each}
  </div>

  <div class="input-dock">
    {#if suggestions.length > 0}
      <div class="ac-popup">
        <div class="ac-head">
          <span>Suggestions (Tab complete · ↑↓ select · Esc hide)</span>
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
      <div class="hl-input-stack">
        <div class="hl-underlay" aria-hidden="true">
          {#if input}
            {@html highlightedPromptHtml}
          {:else}
            <span class="hl-placeholder">Type command (Tab autocomplete): status, random, search, capture, theme…</span>
          {/if}
        </div>
        <input
          bind:this={inputEl}
          bind:value={input}
          oninput={() => {
            sugIndex = 0;
            hideSuggestions = false;
          }}
          onkeydown={onKey}
          spellcheck="false"
          autocomplete="off"
          aria-label="ARK Console command input"
        />
      </div>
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
  .tui-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    background: var(--ark-bg-elev);
    border-bottom: 1px solid var(--ark-line);
    flex-wrap: wrap;
  }
  .tui-title,
  .tui-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .tui-pill {
    font-size: 10.5px;
    padding: 1px 6px;
    border-radius: 99px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
    text-transform: lowercase;
  }
  .tui-btn {
    font-size: 11px;
    padding: 3px 8px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
  }
  .quick-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--ark-line);
    background: color-mix(in srgb, var(--ark-bg-elev) 55%, var(--ark-bg-card));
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
    border-color: var(--ark-accent);
  }
  .scrollback {
    flex: 1;
    overflow-y: auto;
    padding: 12px 15px;
    display: grid;
    align-content: start;
    gap: 7px;
    cursor: text;
  }
  .ln-block {
    display: grid;
    gap: 4px;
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
    display: flex;
    gap: 7px;
    align-items: baseline;
  }
  .prompt-inline {
    color: var(--ark-ok);
    font-weight: 700;
    flex-shrink: 0;
  }
  .ln-out {
    color: var(--ark-ink);
  }
  .ln-ok {
    color: var(--ark-ok);
  }
  .ln-err {
    color: var(--ark-danger);
  }
  .ln-actions {
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    padding-left: 10px;
  }
  .res-chip {
    font-size: 11.5px;
    padding: 3px 9px;
    border-radius: 6px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    color: var(--ark-ink);
  }
  .res-chip:hover {
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 12%, var(--ark-bg-elev));
  }
  .timing {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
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
    color: var(--ark-ok);
    font-weight: 700;
    flex-shrink: 0;
  }
  .hl-input-stack {
    position: relative;
    flex: 1;
    min-width: 0;
    height: 22px;
    display: flex;
    align-items: center;
  }
  .hl-underlay,
  .hl-input-stack input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    padding: 0;
    border: 0;
    background: transparent;
    font-family: var(--ark-mono);
    font-size: 12.5px;
    line-height: 22px;
    letter-spacing: 0;
    white-space: pre;
    overflow: hidden;
  }
  .hl-underlay {
    pointer-events: none;
    color: var(--ark-ink);
  }
  .hl-placeholder {
    color: var(--ark-ink-muted);
    opacity: 0.72;
  }
  .hl-input-stack input {
    color: transparent;
    caret-color: var(--ark-ink);
    outline: none;
    box-shadow: none;
  }
  .hl-input-stack input:focus {
    border: 0;
    outline: none;
  }
  /* Syntax Highlight Tokens */
  .console :global(.tok-verb) {
    color: var(--ark-ok);
    font-weight: 700;
  }
  .console :global(.tok-verb-err) {
    color: var(--ark-danger);
    text-decoration: underline wavy var(--ark-danger);
  }
  .console :global(.tok-enum) {
    color: var(--ark-warn);
    font-weight: 600;
  }
  .console :global(.tok-pkg) {
    color: var(--ark-ok);
    opacity: 0.9;
  }
  .console :global(.tok-num) {
    color: color-mix(in srgb, var(--ark-accent) 85%, var(--ark-warn));
    font-weight: 600;
  }
  .console :global(.tok-str) {
    color: var(--ark-warn);
    font-style: italic;
  }
  .console :global(.tok-arg) {
    color: var(--ark-ink);
  }
  .run-btn {
    padding: 4px 7px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
  }
</style>
