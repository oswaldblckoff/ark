<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { MotionTier, SavedNoteSummary, TrashedNoteSummary } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    initialNotePath?: string;
    notes: SavedNoteSummary[];
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { initialNotePath, notes, motionTier, onRefreshEngine }: Props = $props();

  let sideMode = $state<"active" | "trash">("active");
  let trashedNotes = $state<TrashedNoteSummary[]>([]);

  let notePath = $state("ideas/field-note");
  let noteTitle = $state("New Field Note");
  let noteBody = $state("# Key Observations\n\nLink any knowledge concept using [[Welcome to ARK Ecosystem]].");
  let clipUrl = $state("");
  let status = $state<string | null>(null);

  async function refreshTrash() {
    try {
      trashedNotes = await invoke<TrashedNoteSummary[]>("list_vault_trash");
    } catch {}
  }

  async function selectNote(item: SavedNoteSummary) {
    notePath = item.entry_path.replace(/^notes\//, "").replace(/\.md$/i, "");
    noteTitle = item.title;
    try {
      noteBody = await invoke<string>("read_vault_note_raw", { entryPath: item.entry_path });
      status = null;
    } catch (err) {
      status = String(err);
    }
  }

  function startNewNote() {
    sideMode = "active";
    notePath = `idea-${Date.now().toString(36).slice(-4)}`;
    noteTitle = "Untitled Note";
    noteBody = "";
    status = null;
  }

  async function saveNote() {
    if (!noteTitle.trim()) return;
    try {
      const saved = await invoke<SavedNoteSummary>("save_vault_note", {
        noteRelPath: notePath.trim() || "untitled",
        title: noteTitle.trim(),
        markdownBody: noteBody,
      });
      await onRefreshEngine();
      status = `Saved & indexed ${saved.entry_path}`;
    } catch (err) {
      status = String(err);
    }
  }

  async function moveToTrash(entryPath: string) {
    try {
      await invoke("delete_vault_note", { entryPath });
      await onRefreshEngine();
      await refreshTrash();
      status = `Moved "${entryPath}" to Trash (can be restored anytime).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function restoreFromTrash(trashId: string) {
    try {
      const restored = await invoke<SavedNoteSummary>("restore_vault_trash_item", { trashId });
      await onRefreshEngine();
      await refreshTrash();
      status = `Restored "${restored.title}" from Trash.`;
      await selectNote(restored);
      sideMode = "active";
    } catch (err) {
      status = String(err);
    }
  }

  async function purgeFromTrash(trashId: string) {
    try {
      await invoke("purge_vault_trash_item", { trashId });
      await refreshTrash();
      status = "Permanently deleted item from Trash.";
    } catch (err) {
      status = String(err);
    }
  }

  async function emptyAllTrash() {
    try {
      const count = await invoke<number>("empty_vault_trash_cmd");
      await refreshTrash();
      status = `Emptied Trash (${count} item(s) permanently removed).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function clipWebPage() {
    if (!clipUrl.trim()) return;
    status = "Fetching & sanitizing web article for offline Vault…";
    try {
      const clipped = await invoke<{ entry_path: string; title: string }>("clip_web_url", {
        url: clipUrl.trim(),
      });
      clipUrl = "";
      await onRefreshEngine();
      status = `Clipped "${clipped.title}" offline`;
      workspaceStore.openDocument("ark:pkg:user.vault", clipped.entry_path, clipped.title, "split");
    } catch (err) {
      status = String(err);
    }
  }

  $effect(() => {
    void refreshTrash();
    if (initialNotePath) {
      const match = notes.find((n) => n.entry_path === initialNotePath);
      if (match) void selectNote(match);
    }
  });
</script>

<div class="vault-layout">
  <aside class="notes-sidebar">
    <div class="side-tabs">
      <button
        type="button"
        class={["side-tab", sideMode === "active" && "active"]}
        onclick={() => (sideMode = "active")}
      >
        <ArkIcon name="src-note" size={14} {motionTier} />
        Notes ({notes.length})
      </button>
      <button
        type="button"
        class={["side-tab", sideMode === "trash" && "active"]}
        onclick={() => {
          sideMode = "trash";
          void refreshTrash();
        }}
      >
        <ArkIcon name="ui-trash" size={14} {motionTier} />
        Trash ({trashedNotes.length})
      </button>
      <button type="button" class="ark-btn" title="New Note" onclick={startNewNote}>
        <ArkIcon name="ui-plus" size={14} {motionTier} />
      </button>
    </div>

    {#if sideMode === "active"}
      <div class="clip-bar">
        <input
          bind:value={clipUrl}
          onkeydown={(e) => e.key === "Enter" && clipWebPage()}
          placeholder="https://… Web Clipper"
        />
        <button type="button" class="ark-btn" title="Save Web Page Offline" onclick={clipWebPage}>
          <ArkIcon name="act-clip-web" size={15} {motionTier} />
        </button>
      </div>

      <div class="notes-list">
        {#each notes as item}
          <div class="note-row">
            <button type="button" class="note-pick" onclick={() => selectNote(item)}>
              <ArkIcon
                name={item.kind === "clip" ? "src-webclip" : "src-note"}
                size={16}
                {motionTier}
              />
              <div class="note-meta">
                <strong>{item.title}</strong>
                <span class="ark-mono">{item.entry_path} · {item.outgoing_link_count} links</span>
              </div>
            </button>
            <button
              type="button"
              title="Open Rendered Note (Shift+Click to split)"
              onclick={(e) =>
                workspaceStore.openDocument(
                  "ark:pkg:user.vault",
                  item.entry_path,
                  item.title,
                  e.shiftKey ? "split" : "current",
                )}
            >
              <ArkIcon name="src-book" size={14} {motionTier} />
            </button>
            <button
              type="button"
              title="Move to Trash"
              onclick={() => moveToTrash(item.entry_path)}
            >
              <ArkIcon name="ui-trash" size={14} {motionTier} />
            </button>
          </div>
        {:else}
          <p class="empty-msg">Vault is empty. Click + to create a note.</p>
        {/each}
      </div>
    {:else}
      {#if trashedNotes.length > 0}
        <div style="display:flex;justify-content:space-between;align-items:center;font-size:11.5px">
          <span style="color:var(--ark-ink-muted)">Deleted notes stay safe here</span>
          <button
            type="button"
            class="ark-btn"
            style="color:var(--ark-danger);padding:3px 8px;font-size:11.5px"
            onclick={emptyAllTrash}
          >
            Empty Trash
          </button>
        </div>
      {/if}

      <div class="notes-list">
        {#each trashedNotes as tr}
          <div class="note-row">
            <div class="note-pick" style="display:flex;align-items:center;gap:7px">
              <ArkIcon name="src-note" size={15} {motionTier} />
              <div class="note-meta">
                <strong>{tr.title}</strong>
                <span class="ark-mono">{tr.original_entry_path}</span>
              </div>
            </div>
            <button
              type="button"
              title="Restore Note"
              style="color:var(--ark-ok)"
              onclick={() => restoreFromTrash(tr.trash_id)}
            >
              <ArkIcon name="ui-refresh" size={14} {motionTier} />
            </button>
            <button
              type="button"
              title="Delete Permanently"
              style="color:var(--ark-danger)"
              onclick={() => purgeFromTrash(tr.trash_id)}
            >
              <ArkIcon name="ui-close" size={14} {motionTier} />
            </button>
          </div>
        {:else}
          <p class="empty-msg">Recycle Bin is empty.</p>
        {/each}
      </div>
    {/if}
  </aside>

  <section class="editor-pane">
    <div class="editor-top">
      <input bind:value={notePath} class="ark-mono" placeholder="folder/slug" style="width:185px" />
      <input bind:value={noteTitle} placeholder="Note Title" style="flex:1;font-weight:650" />
      <button type="button" class="ark-btn-primary" onclick={saveNote}>
        <ArkIcon name="ui-check" size={15} {motionTier} />
        Save &amp; Index
      </button>
      <button
        type="button"
        class="ark-btn"
        title="Open Rendered Reader Side-by-Side (Clickable [[WikiLinks]]!)"
        onclick={async () => {
          await saveNote();
          const clean = notePath.trim().replace(/\.md$/i, "");
          const normalized = clean.startsWith("notes/") ? `${clean}.md` : `notes/${clean}.md`;
          workspaceStore.openDocument("ark:pkg:user.vault", normalized, noteTitle, "split");
        }}
      >
        <ArkIcon name="ui-sidebar" size={15} {motionTier} />
        Read &amp; Follow Links
      </button>
    </div>

    <textarea
      bind:value={noteBody}
      class="md-area ark-mono"
      placeholder="Write Markdown notes. Use [[Concept Title]] or [Label](other-note.md) — click 'Read & Follow Links' to navigate them!"
    ></textarea>

    {#if status}
      <div class="status-bar">{status}</div>
    {/if}
  </section>
</div>

<style>
  .vault-layout {
    height: 100%;
    display: grid;
    grid-template-columns: 295px 1fr;
    overflow: hidden;
  }
  .notes-sidebar {
    border-right: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    padding: 11px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow-y: auto;
  }
  .side-tabs,
  .clip-bar,
  .editor-top {
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .side-tab {
    flex: 1;
    justify-content: center;
    font-size: 12px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    padding: 5px 7px;
  }
  .side-tab.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
  .clip-bar input {
    flex: 1;
    min-width: 0;
  }
  .notes-list {
    display: grid;
    gap: 5px;
  }
  .note-row {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 4px 6px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .note-pick {
    flex: 1;
    min-width: 0;
    text-align: left;
    padding: 4px;
  }
  .note-meta {
    display: grid;
    min-width: 0;
  }
  .note-meta strong {
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .note-meta span {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .empty-msg {
    font-size: 12px;
    color: var(--ark-ink-muted);
    text-align: center;
    padding: 18px 8px;
  }
  .editor-pane {
    padding: 14px 16px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow: hidden;
  }
  .md-area {
    flex: 1;
    width: 100%;
    resize: none;
    padding: 14px;
    line-height: 1.6;
    font-size: 13.5px;
  }
  .status-bar {
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  @media (max-width: 720px) {
    .vault-layout {
      grid-template-columns: 1fr;
    }
    .notes-sidebar {
      max-height: 210px;
      border-right: 0;
      border-bottom: 1px solid var(--ark-line);
    }
  }
</style>
