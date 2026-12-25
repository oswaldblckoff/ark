<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { BUILTIN_THEMES, themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { FusedSearchResult, MotionTier, ResourceMode } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";

  interface Props {
    open: boolean;
    motionTier: MotionTier;
    onClose: () => void;
    onSetResourceMode: (mode: ResourceMode) => void;
    onRefreshEngine: () => void;
  }

  let {
    open,
    motionTier,
    onClose,
    onSetResourceMode,
    onRefreshEngine,
  }: Props = $props();

  interface CommandAction {
    id: string;
    label: string;
    hint: string;
    icon: string;
    run: (inSplit?: boolean) => void;
  }

  let query = $state("");
  let selectedIdx = $state(0);
  let searchHits = $state<FusedSearchResult[]>([]);
  let instantAnswer = $state<{ label: string; value: string; detail?: string } | null>(null);
  let inputEl = $state<HTMLInputElement | null>(null);

  const COMMANDS: CommandAction[] = [
    {
      id: ":split v",
      label: "Split Active Tile Right",
      hint: "Alt+\\",
      icon: "ui-sidebar",
      run: () => workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, "row"),
    },
    {
      id: ":split h",
      label: "Split Active Tile Down",
      hint: "Alt+-",
      icon: "ui-sidebar",
      run: () => workspaceStore.splitLeaf(workspaceStore.activeLeaf.id, "col"),
    },
    {
      id: ":zen",
      label: "Toggle Zen Focus Mode",
      hint: "F11",
      icon: "ui-fullscreen",
      run: () => (workspaceStore.zenMode = !workspaceStore.zenMode),
    },
    {
      id: ":console",
      label: "Open ARK TUI Console Tile",
      hint: "Shift+Enter to split",
      icon: "tool-cyber",
      run: (split) => workspaceStore.openView("console", split ? { inSplit: "row" } : {}),
    },
    {
      id: ":new note",
      label: "Create Personal Markdown Note",
      hint: "Personal Vault",
      icon: "src-note",
      run: (split) => workspaceStore.openView("vault", split ? { inSplit: "row" } : {}),
    },
    {
      id: ":atlas",
      label: "Explore Hybrid Knowledge Graph & Maps",
      hint: "Atlas Mode",
      icon: "nav-atlas",
      run: (split) => workspaceStore.openView("atlas", split ? { inSplit: "row" } : {}),
    },
    {
      id: ":porter",
      label: "ARK Porter · Transfer App & Knowledge Bundle",
      hint: "USB / Wi-Fi QR / ESP32",
      icon: "nav-porter",
      run: (split) => workspaceStore.openView("porter", split ? { inSplit: "row" } : {}),
    },
    {
      id: ":profile operator",
      label: "Switch Visual Profile → Linux / Operator",
      hint: "Sharp tiling, Waybar workspaces",
      icon: "dev-desktop",
      run: () => themeStore.setProfile("operator"),
    },
    {
      id: ":profile everyday",
      label: "Switch Visual Profile → Everyday Editorial",
      hint: "Calm rounded layout",
      icon: "ui-theme-light",
      run: () => themeStore.setProfile("everyday"),
    },
    {
      id: ":mode eco",
      label: "Resource Mode → Eco (Static Icons, Battery Saver)",
      hint: "Governor",
      icon: "mode-eco",
      run: () => onSetResourceMode("eco"),
    },
    {
      id: ":mode balanced",
      label: "Resource Mode → Balanced",
      hint: "Governor",
      icon: "mode-balanced",
      run: () => onSetResourceMode("balanced"),
    },
    {
      id: ":mode performance",
      label: "Resource Mode → Performance (Full Tactile Lottie)",
      hint: "Governor",
      icon: "mode-performance",
      run: () => onSetResourceMode("performance"),
    },
    ...BUILTIN_THEMES.map((t) => ({
      id: `:theme ${t.id}`,
      label: `Theme → ${t.name}`,
      hint: t.bg,
      icon: t.isDark ? "ui-theme-dark" : "ui-theme-light",
      run: () => themeStore.setTheme(t.id),
    })),
    ...[0, 1, 2, 3].map((idx) => ({
      id: `:ws ${idx + 1}`,
      label: `Switch to Virtual Workspace [${idx + 1}]`,
      hint: `Alt+${idx + 1}`,
      icon: "nav-library",
      run: () => workspaceStore.switchWorkspace(idx),
    })),
  ];

  const isCommandMode = $derived(
    query.trimStart().startsWith(":") || query.trimStart().startsWith(">"),
  );

  const filteredCommands = $derived.by(() => {
    const clean = query.trim().replace(/^[:>]\s*/, "").toLowerCase();
    if (!clean) return COMMANDS.slice(0, 8);
    return COMMANDS.filter(
      (c) => c.id.toLowerCase().includes(clean) || c.label.toLowerCase().includes(clean),
    ).slice(0, 10);
  });

  async function evaluateLiveInput(raw: string) {
    const trimmed = raw.trim();
    if (!trimmed || trimmed.startsWith(":") || trimmed.startsWith(">")) {
      instantAnswer = null;
      searchHits = [];
      return;
    }

    // 1. Check live unit conversion pattern: "<number> <from> to|in <to>"
    const unitMatch = trimmed.match(/^([+-]?\d+(?:\.\d+)?)\s+([a-zA-Z0-9_/]+)\s+(?:to|in)\s+([a-zA-Z0-9_/]+)$/i);
    if (unitMatch) {
      try {
        const res = await invoke<{ formatted: string; category: string }>("convert_units_tool", {
          value: Number(unitMatch[1]),
          fromUnit: unitMatch[2],
          toUnit: unitMatch[3],
        });
        instantAnswer = {
          label: `Unit Conversion (${res.category})`,
          value: res.formatted,
        };
      } catch {
        instantAnswer = null;
      }
    } else if (/[0-9]/.test(trimmed) && /^[0-9a-fxob+\-*/^().%\sA-Za-z_]+$/.test(trimmed) && /[+\-*/^()]|^0[xbo]/i.test(trimmed)) {
      try {
        const calc = await invoke<{ formatted: string; hex_int: string | null }>(
          "eval_scientific_calc",
          { expression: trimmed },
        );
        instantAnswer = {
          label: "Scientific Calculator",
          value: calc.formatted,
          detail: calc.hex_int ?? undefined,
        };
      } catch {
        instantAnswer = null;
      }
    } else {
      instantAnswer = null;
    }

    // 2. Hybrid RRF Search across all knowledge bases & Vault
    try {
      searchHits = await invoke<FusedSearchResult[]>("search_knowledge", {
        queryText: trimmed,
        mode: "hybrid",
        limit: 10,
      });
    } catch {
      searchHits = [];
    }
  }

  $effect(() => {
    if (open) {
      query = "";
      selectedIdx = 0;
      instantAnswer = null;
      searchHits = [];
      queueMicrotask(() => inputEl?.focus());
    }
  });

  function onInput() {
    selectedIdx = 0;
    void evaluateLiveInput(query);
  }

  async function executeSelection(inSplit = false) {
    const trimmed = query.trim();

    // Direct `:clip https://...` quick command
    if (/^[:>]clip\s+https?:\/\//i.test(trimmed)) {
      const url = trimmed.replace(/^[:>]clip\s+/i, "").trim();
      try {
        const clipped = await invoke<{ entry_path: string; title: string }>("clip_web_url", { url });
        onRefreshEngine();
        workspaceStore.openDocument("ark:pkg:user.vault", clipped.entry_path, clipped.title, inSplit ? "split" : "current");
        onClose();
      } catch {}
      return;
    }

    if (isCommandMode || (!searchHits.length && !instantAnswer)) {
      const cmd = filteredCommands[selectedIdx];
      if (cmd) {
        cmd.run(inSplit);
        onClose();
      }
      return;
    }

    if (instantAnswer && selectedIdx === 0) {
      await navigator.clipboard.writeText(instantAnswer.value).catch(() => {});
      onClose();
      return;
    }

    const offset = instantAnswer ? 1 : 0;
    const hit = searchHits[selectedIdx - offset];
    if (hit) {
      workspaceStore.openDocument(
        hit.package_id,
        hit.entry_path,
        hit.title,
        inSplit ? "split" : "current",
      );
      onClose();
    } else if (filteredCommands[0]) {
      filteredCommands[0].run(inSplit);
      onClose();
    }
  }

  function handleKey(e: KeyboardEvent) {
    const total = isCommandMode
      ? filteredCommands.length
      : (instantAnswer ? 1 : 0) + (searchHits.length || filteredCommands.length);

    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      if (total > 0) selectedIdx = (selectedIdx + 1) % total;
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      if (total > 0) selectedIdx = (selectedIdx - 1 + total) % total;
    } else if (e.key === "Enter") {
      e.preventDefault();
      void executeSelection(e.shiftKey);
    }
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="overlay" onclick={(e) => e.target === e.currentTarget && onClose()}>
    <div class="palette" role="dialog" aria-label="Command and Search Palette">
      <div class="input-bar">
        <ArkIcon name="act-search" size={18} {motionTier} />
        <input
          bind:this={inputEl}
          bind:value={query}
          oninput={onInput}
          onkeydown={handleKey}
          placeholder="Search encyclopaedias & notes, compute '150 psi to bar' / '2^16', or type ':split', ':theme'…"
        />
        <kbd>ESC</kbd>
      </div>

      <div class="results">
        {#if !isCommandMode && instantAnswer}
          <button
            type="button"
            class={["item instant-card", selectedIdx === 0 && "selected"]}
            onclick={() => void executeSelection(false)}
          >
            <ArkIcon name="tool-calc" size={18} {motionTier} />
            <div class="item-body">
              <span class="item-sub">{instantAnswer.label} · Enter to copy</span>
              <strong class="instant-val ark-mono">
                {instantAnswer.value}
                {#if instantAnswer.detail}
                  <span style="opacity:0.65;font-weight:400"> ({instantAnswer.detail})</span>
                {/if}
              </strong>
            </div>
            <ArkIcon name="ui-copy" size={15} {motionTier} />
          </button>
        {/if}

        {#if !isCommandMode && searchHits.length > 0}
          <div class="group-title">Knowledge Results (Enter: Open · Shift+Enter: Split Tile)</div>
          {#each searchHits as hit, i}
            <button
              type="button"
              class={["item", selectedIdx === (instantAnswer ? 1 : 0) + i && "selected"]}
              onclick={(e) => {
                selectedIdx = (instantAnswer ? 1 : 0) + i;
                void executeSelection(e.shiftKey);
              }}
            >
              <ArkIcon
                name={hit.package_id.includes("vault") ? "src-note" : "src-wiki"}
                size={17}
                {motionTier}
              />
              <div class="item-body">
                <div class="item-top">
                  <span class="item-title">{hit.title}</span>
                  <span class="item-hint ark-mono">{hit.package_id.replace("ark:pkg:", "")}</span>
                </div>
                <div class="item-snippet">{@html hit.snippet}</div>
              </div>
            </button>
          {/each}
        {:else}
          <div class="group-title">
            {isCommandMode ? "ARK Commands" : "Quick Actions & Commands (Prefix with ':' for full list)"}
          </div>
          {#each filteredCommands as cmd, i}
            <button
              type="button"
              class={["item", selectedIdx === (!isCommandMode && instantAnswer ? 1 : 0) + i && "selected"]}
              onclick={(e) => {
                selectedIdx = (!isCommandMode && instantAnswer ? 1 : 0) + i;
                void executeSelection(e.shiftKey);
              }}
            >
              <ArkIcon name={cmd.icon} size={17} {motionTier} />
              <div class="item-body">
                <div class="item-top">
                  <span class="item-title">{cmd.label}</span>
                  <span class="item-hint ark-mono">{cmd.id} · {cmd.hint}</span>
                </div>
              </div>
            </button>
          {/each}
        {/if}
      </div>
    </div>
  </div>
{/if}

<style>
  .overlay {
    position: fixed;
    inset: 0;
    background: rgba(15, 13, 15, 0.52);
    backdrop-filter: blur(4px);
    display: grid;
    justify-items: center;
    align-items: start;
    padding-top: min(11vh, 96px);
    z-index: 100;
  }
  .palette {
    width: min(660px, calc(100% - 28px));
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: calc(var(--ark-radius) + 2px);
    box-shadow: 0 28px 80px rgba(0, 0, 0, 0.42);
    overflow: hidden;
  }
  .input-bar {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 13px 15px;
    border-bottom: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }
  .input-bar input {
    flex: 1;
    border: 0;
    background: transparent;
    padding: 0;
    font-size: 14.5px;
  }
  kbd {
    font-family: var(--ark-mono);
    font-size: 10.5px;
    padding: 2px 6px;
    border: 1px solid var(--ark-line);
    border-radius: 5px;
    color: var(--ark-ink-muted);
  }
  .results {
    max-height: min(62vh, 450px);
    overflow-y: auto;
    padding: 7px;
    display: grid;
    gap: 3px;
  }
  .group-title {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.09em;
    text-transform: uppercase;
    color: var(--ark-ink-muted);
    padding: 6px 9px 3px;
  }
  .item {
    width: 100%;
    text-align: left;
    padding: 8px 10px;
    border-radius: var(--ark-radius-sm);
    align-items: flex-start;
    gap: 10px;
  }
  .item.selected,
  .item:hover {
    background: color-mix(in srgb, var(--ark-ink) 9%, transparent);
  }
  .instant-card {
    border: 1px solid var(--ark-line-strong);
    background: var(--ark-bg-elev);
    align-items: center;
  }
  .instant-val {
    font-size: 17px;
    display: block;
  }
  .item-body {
    flex: 1;
    min-width: 0;
  }
  .item-top {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
  }
  .item-title {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .item-hint,
  .item-sub {
    font-size: 11px;
    color: var(--ark-ink-muted);
    flex-shrink: 0;
  }
  .item-snippet {
    font-size: 12px;
    color: var(--ark-ink-muted);
    margin-top: 2px;
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }
  .item-snippet :global(b) {
    color: var(--ark-ink);
    background: color-mix(in srgb, var(--ark-accent) 18%, transparent);
    padding: 0 2px;
    border-radius: 3px;
  }
</style>
