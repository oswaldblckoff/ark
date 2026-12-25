<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { MotionTier, SavedNoteSummary } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    initialNotePath?: string;
    notes: SavedNoteSummary[];
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { initialNotePath, notes, motionTier, onRefreshEngine }: Props = $props();

  let notePath = $state("ideas/field-note");
  let noteTitle = $state("New Field Note");
  let noteBody = $state("# Key Observations\n\nLink any knowledge concept using [[Welcome to ARK Ecosystem]].");
  let clipUrl = $state("");
  let status = $state<string | null>(null);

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
    notePath = `notes/idea-${Date.now().toString(36).slice(-4)}`;
    noteTitle = "Untitled Note";
    noteBody = "";
    status = null;
  }

  async function saveNote() {
    if (!noteTitle.trim()) return;
    try {
      const saved = await invoke<SavedNoteSummary>("save_vault_note", {
        noteRelPath: notePath.trim() || "notes/untitled",
        title: noteTitle.trim(),
        markdownBody: noteBody,
      });
      await onRefreshEngine();
      status = `Saved & indexed ${saved.entry_path}`;
    } catch (err) {
      status = String(err);
    }
  }

  async function removeNote(entryPath: string) {
    try {
      await invoke("delete_vault_note", { entryPath });
      await onRefreshEngine();
      status = `Deleted ${entryPath}`;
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
    if (initialNotePath) {
      const match = notes.find((n) => n.entry_path === initialNotePath);
      if (match) void selectNote(match);
    }
  });
</script>

<div class="vault-layout">
  <aside class="notes-sidebar">
    <div class="side-head">
      <strong>Personal Vault ({notes.length})</strong>
      <button type="button" class="ark-btn" onclick={startNewNote}>
        <ArkIcon name="ui-plus" size={14} {motionTier} />
        New
      </button>
    </div>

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
          <button type="button" title="Delete Note" onclick={() => removeNote(item.entry_path)}>
            <ArkIcon name="ui-trash" size={14} {motionTier} />
          </button>
        </div>
      {/each}
    </div>
  </aside>

  <section class="editor-pane">
    <div class="editor-top">
      <input bind:value={notePath} class="ark-mono" placeholder="folder/slug" style="width:190px" />
      <input bind:value={noteTitle} placeholder="Note Title" style="flex:1;font-weight:650" />
      <button type="button" class="ark-btn-primary" onclick={saveNote}>
        <ArkIcon name="ui-check" size={15} {motionTier} />
        Save &amp; Index
      </button>
      <button
        type="button"
        class="ark-btn"
        title="Preview Rendered Markdown Side-by-Side"
        onclick={async () => {
          await saveNote();
          const normalized = notePath.trim().startsWith("notes/")
            ? `${notePath.trim().replace(/\.md$/i, "")}.md`
            : `notes/${notePath.trim().replace(/\.md$/i, "")}.md`;
          workspaceStore.openDocument("ark:pkg:user.vault", normalized, noteTitle, "split");
        }}
      >
        <ArkIcon name="ui-sidebar" size={15} {motionTier} />
        Split Preview
      </button>
    </div>

    <textarea
      bind:value={noteBody}
      class="md-area ark-mono"
      placeholder="Write Markdown notes. Use [[Article Title]] to connect with encyclopaedias & graph, or geo:lat,lon to pin on maps…"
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
    grid-template-columns: 280px 1fr;
    overflow: hidden;
  }
  .notes-sidebar {
    border-right: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
    overflow-y: auto;
  }
  .side-head,
  .clip-bar,
  .editor-top {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .side-head {
    justify-content: space-between;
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
      max-height: 200px;
      border-right: 0;
      border-bottom: 1px solid var(--ark-line);
    }
  }
</style>
