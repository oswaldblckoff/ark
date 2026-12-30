<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { MotionTier, SavedNoteSummary } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";

  interface Props {
    open: boolean;
    motionTier: MotionTier;
    onClose: () => void;
    onSaved: () => Promise<void>;
  }

  let { open, motionTier, onClose, onSaved }: Props = $props();

  let destination = $state<"daily" | "inbox">("daily");
  let customTitle = $state("");
  let body = $state("");
  let saving = $state(false);
  let errorMsg = $state<string | null>(null);
  let textareaEl = $state<HTMLTextAreaElement | null>(null);

  const QUICK_TAGS = ["#idea", "#todo", "#research", "#quote"];

  $effect(() => {
    if (open) {
      errorMsg = null;
      setTimeout(() => textareaEl?.focus(), 20);
    }
  });

  function appendQuickTag(tag: string) {
    const sep = body.length === 0 || body.endsWith(" ") || body.endsWith("\n") ? "" : " ";
    body = `${body}${sep}${tag} `;
    textareaEl?.focus();
  }

  async function submitCapture(openInVaultAfter = false) {
    if (!body.trim() || saving) return;
    saving = true;
    errorMsg = null;
    try {
      const saved = await invoke<SavedNoteSummary>("quick_capture_vault_note", {
        destination,
        markdownText: body.trim(),
        customTitle: destination === "inbox" && customTitle.trim() ? customTitle.trim() : null,
      });
      body = "";
      customTitle = "";
      await onSaved();
      onClose();
      if (openInVaultAfter) {
        workspaceStore.openView("vault", { notePath: saved.entry_path });
      }
    } catch (err) {
      errorMsg = String(err);
    } finally {
      saving = false;
    }
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      onClose();
    } else if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      void submitCapture(e.shiftKey);
    }
  }
</script>

{#if open}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="qc-overlay" onclick={onClose} onkeydown={handleKeydown}>
    <div class="qc-modal" onclick={(e) => e.stopPropagation()}>
      <div class="qc-head">
        <div class="qc-title">
          <ArkIcon name="nav-vault" size={16} {motionTier} />
          <strong>Quick Capture</strong>
        </div>

        <div class="dest-pills" role="group" aria-label="Capture Destination">
          <button
            type="button"
            class={["d-pill", destination === "daily" && "active"]}
            onclick={() => (destination = "daily")}
          >
            Today's Daily Log
          </button>
          <button
            type="button"
            class={["d-pill", destination === "inbox" && "active"]}
            onclick={() => (destination = "inbox")}
          >
            Inbox Note
          </button>
        </div>

        <button type="button" class="qc-close" onclick={onClose} aria-label="Close">
          <ArkIcon name="ui-close" size={14} motionTier="off" />
        </button>
      </div>

      {#if destination === "inbox"}
        <input
          bind:value={customTitle}
          placeholder="Optional title (defaults to first line)…"
          class="qc-input"
        />
      {/if}

      <textarea
        bind:this={textareaEl}
        bind:value={body}
        rows="4"
        class="qc-textarea ark-mono"
        placeholder={destination === "daily"
          ? "Jot down a thought, snippet, [[WikiLink]], or #tag — appended with timestamp to today's Daily Log…"
          : "Capture a new standalone note in notes/inbox/ with #tags or [[WikiLinks]]…"}
      ></textarea>

      <div class="qc-foot">
        <div class="tag-chips">
          {#each QUICK_TAGS as tg}
            <button type="button" class="t-chip ark-mono" onclick={() => appendQuickTag(tg)}>
              {tg}
            </button>
          {/each}
        </div>

        <div class="qc-btns">
          <button
            type="button"
            class="ark-btn"
            disabled={!body.trim() || saving}
            onclick={() => void submitCapture(true)}
          >
            Save &amp; Open
          </button>
          <button
            type="button"
            class="ark-btn-primary"
            disabled={!body.trim() || saving}
            title="Ctrl+Enter"
            onclick={() => void submitCapture(false)}
          >
            {saving ? "Saving…" : "Capture (Ctrl+↵)"}
          </button>
        </div>
      </div>

      {#if errorMsg}
        <div class="qc-err">{errorMsg}</div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .qc-overlay {
    position: fixed;
    inset: 0;
    z-index: 120;
    background: rgba(12, 11, 13, 0.5);
    backdrop-filter: blur(4px);
    display: grid;
    justify-items: center;
    align-items: start;
    padding-top: min(14vh, 110px);
  }
  .qc-modal {
    width: min(560px, calc(100% - 20px));
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: calc(var(--ark-radius) + 2px);
    padding: 14px 16px;
    box-shadow: 0 26px 70px rgba(0, 0, 0, 0.4);
    display: grid;
    gap: 10px;
  }
  .qc-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    flex-wrap: wrap;
  }
  .qc-title {
    display: flex;
    align-items: center;
    gap: 7px;
    font-size: 14px;
  }
  .dest-pills {
    display: inline-flex;
    gap: 2px;
    padding: 2px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .d-pill {
    padding: 4px 10px;
    font-size: 11.5px;
    border-radius: 5px;
    color: var(--ark-ink-muted);
  }
  .d-pill.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .qc-close {
    padding: 4px;
    color: var(--ark-ink-muted);
  }
  .qc-input {
    width: 100%;
    font-size: 13px;
  }
  .qc-textarea {
    width: 100%;
    resize: vertical;
    font-size: 13px;
    line-height: 1.5;
  }
  .qc-foot {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .tag-chips {
    display: flex;
    gap: 5px;
    flex-wrap: wrap;
  }
  .t-chip {
    font-size: 11px;
    padding: 3px 8px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
  }
  .t-chip:hover {
    color: var(--ark-ink);
    border-color: var(--ark-line-strong);
  }
  .qc-btns {
    display: flex;
    gap: 6px;
    margin-left: auto;
  }
  .qc-err {
    font-size: 12px;
    color: var(--ark-danger);
  }
</style>
