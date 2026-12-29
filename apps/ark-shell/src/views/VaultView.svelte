<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { MotionTier, SavedNoteSummary, TrashedNoteSummary } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";
  import ArkLottie from "../components/ArkLottie.svelte";
  import FolderTreeNode, { type TreeBranch } from "../components/FolderTreeNode.svelte";

  interface Props {
    initialNotePath?: string;
    notes: SavedNoteSummary[];
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { initialNotePath, notes, motionTier, onRefreshEngine }: Props = $props();

  let sideMode = $state<"active" | "trash">("active");
  let trashedNotes = $state<TrashedNoteSummary[]>([]);
  let folders = $state<string[]>([]);
  let expandedFolders = $state<Set<string>>(new Set(["welcome"]));
  let activeFolder = $state<string>("");
  let noteSearch = $state("");

  let showNewFolderBox = $state(false);
  let newFolderName = $state("");

  let currentEntryPath = $state<string>("");
  let noteFolder = $state<string>("");
  let noteSlug = $state("field-note");
  let noteTitle = $state("New Field Note");
  let noteBody = $state(
    "# Key Observations\n\nLink any concept or note using [[Welcome to ARK Ecosystem]].",
  );
  let clipUrl = $state("");
  let status = $state<string | null>(null);

  function extractFolderAndSlug(entryPath: string): { folder: string; slug: string } {
    const clean = entryPath.replace(/^notes\//, "").replace(/^clips\//, "").replace(/\.md$/i, "");
    const lastSlash = clean.lastIndexOf("/");
    if (lastSlash === -1) return { folder: "", slug: clean };
    return { folder: clean.slice(0, lastSlash), slug: clean.slice(lastSlash + 1) };
  }

  // Build recursive folder tree merging explicit empty folders & every note's directory path
  const treeData = $derived.by<{ branches: TreeBranch[]; rootNotes: SavedNoteSummary[] }>(() => {
    const needle = noteSearch.trim().toLowerCase();
    const visibleNotes = needle
      ? notes.filter(
          (n) =>
            n.title.toLowerCase().includes(needle) ||
            n.entry_path.toLowerCase().includes(needle),
        )
      : notes;

    const branchMap = new Map<string, TreeBranch>();
    const ensureBranch = (path: string): TreeBranch => {
      const existing = branchMap.get(path);
      if (existing) return existing;
      const parts = path.split("/");
      const branch: TreeBranch = {
        path,
        name: parts[parts.length - 1],
        children: [],
        notes: [],
      };
      branchMap.set(path, branch);
      if (parts.length > 1) {
        const parentPath = parts.slice(0, -1).join("/");
        const parent = ensureBranch(parentPath);
        if (!parent.children.some((c) => c.path === path)) {
          parent.children.push(branch);
        }
      }
      return branch;
    };

    for (const f of folders) {
      if (f) ensureBranch(f);
    }

    const rootNotes: SavedNoteSummary[] = [];
    for (const n of visibleNotes) {
      if (n.kind === "clip" || n.entry_path.startsWith("clips/")) {
        const clipsBranch = ensureBranch("clips");
        clipsBranch.notes.push(n);
        continue;
      }
      const { folder } = extractFolderAndSlug(n.entry_path);
      if (!folder) {
        rootNotes.push(n);
      } else {
        ensureBranch(folder).notes.push(n);
      }
    }

    const sortBranch = (b: TreeBranch) => {
      b.children.sort((a, c) => a.name.localeCompare(c.name));
      b.notes.sort((a, c) => a.title.localeCompare(c.title));
      b.children.forEach(sortBranch);
    };

    const topBranches = Array.from(branchMap.values()).filter((b) => !b.path.includes("/"));
    topBranches.sort((a, c) => a.name.localeCompare(c.name));
    topBranches.forEach(sortBranch);

    return { branches: topBranches, rootNotes };
  });

  async function refreshFoldersAndTrash() {
    try {
      folders = await invoke<string[]>("list_vault_folders_cmd");
      trashedNotes = await invoke<TrashedNoteSummary[]>("list_vault_trash");
    } catch {}
  }

  function toggleFolder(folderPath: string) {
    const next = new Set(expandedFolders);
    if (next.has(folderPath)) next.delete(folderPath);
    else next.add(folderPath);
    expandedFolders = next;
  }

  async function createNestedFolder() {
    const raw = newFolderName.trim().replace(/^\/+|\/+$/g, "");
    if (!raw) return;
    const fullPath = activeFolder && !raw.includes("/") ? `${activeFolder}/${raw}` : raw;
    try {
      const created = await invoke<string>("create_vault_folder_cmd", {
        folderRelPath: fullPath,
      });
      await refreshFoldersAndTrash();
      const nextExpanded = new Set(expandedFolders);
      const parts = created.split("/");
      let acc = "";
      for (const p of parts) {
        acc = acc ? `${acc}/${p}` : p;
        nextExpanded.add(acc);
      }
      expandedFolders = nextExpanded;
      activeFolder = created;
      newFolderName = "";
      showNewFolderBox = false;
      status = `Created folder "${created}"`;
    } catch (err) {
      status = String(err);
    }
  }

  async function deleteFolder(folderPath: string) {
    try {
      const movedCount = await invoke<number>("delete_vault_folder_cmd", {
        folderRelPath: folderPath,
      });
      if (activeFolder === folderPath || activeFolder.startsWith(`${folderPath}/`)) {
        activeFolder = "";
      }
      await onRefreshEngine();
      await refreshFoldersAndTrash();
      status = `Deleted folder "${folderPath}" (${movedCount} note(s) moved safely to Trash).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function selectNote(item: SavedNoteSummary) {
    currentEntryPath = item.entry_path;
    const parsed = extractFolderAndSlug(item.entry_path);
    noteFolder = item.entry_path.startsWith("clips/") ? "clips" : parsed.folder;
    noteSlug = parsed.slug;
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
    currentEntryPath = "";
    noteFolder = activeFolder;
    noteSlug = `note-${Date.now().toString(36).slice(-4)}`;
    noteTitle = "Untitled Note";
    noteBody = "";
    status = activeFolder ? `New note inside folder "${activeFolder}"` : "New root note";
  }

  async function saveNote() {
    if (!noteTitle.trim()) return;
    const cleanSlug = (noteSlug.trim() || "untitled").replace(/^\/+|\/+$/g, "");
    const relPath = noteFolder ? `${noteFolder}/${cleanSlug}` : cleanSlug;
    try {
      const saved = await invoke<SavedNoteSummary>("save_vault_note", {
        noteRelPath: relPath,
        title: noteTitle.trim(),
        markdownBody: noteBody,
      });
      currentEntryPath = saved.entry_path;
      await onRefreshEngine();
      await refreshFoldersAndTrash();
      status = `Saved & indexed "${saved.entry_path}"`;
    } catch (err) {
      status = String(err);
    }
  }

  async function moveCurrentNoteToFolder(targetFolder: string) {
    noteFolder = targetFolder;
    if (!currentEntryPath || currentEntryPath.startsWith("clips/")) return;
    const cleanSlug = (noteSlug.trim() || "untitled").replace(/^\/+|\/+$/g, "");
    const dstRel = targetFolder ? `${targetFolder}/${cleanSlug}` : cleanSlug;
    try {
      const moved = await invoke<SavedNoteSummary>("move_vault_note_cmd", {
        fromEntryPath: currentEntryPath,
        toRelPath: dstRel,
      });
      currentEntryPath = moved.entry_path;
      if (targetFolder) {
        const nextExpanded = new Set(expandedFolders);
        nextExpanded.add(targetFolder);
        expandedFolders = nextExpanded;
      }
      await onRefreshEngine();
      await refreshFoldersAndTrash();
      status = `Moved note to "${moved.entry_path}"`;
    } catch (err) {
      status = String(err);
    }
  }

  async function moveToTrash(entryPath: string) {
    try {
      await invoke("delete_vault_note", { entryPath });
      if (currentEntryPath === entryPath) currentEntryPath = "";
      await onRefreshEngine();
      await refreshFoldersAndTrash();
      status = `Moved "${entryPath}" to Trash (restorable anytime).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function restoreFromTrash(trashId: string) {
    try {
      const restored = await invoke<SavedNoteSummary>("restore_vault_trash_item", { trashId });
      await onRefreshEngine();
      await refreshFoldersAndTrash();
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
      await refreshFoldersAndTrash();
      status = "Permanently deleted item from Trash.";
    } catch (err) {
      status = String(err);
    }
  }

  async function emptyAllTrash() {
    try {
      const count = await invoke<number>("empty_vault_trash_cmd");
      await refreshFoldersAndTrash();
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
      await refreshFoldersAndTrash();
      status = `Clipped "${clipped.title}" offline`;
      workspaceStore.openDocument("ark:pkg:user.vault", clipped.entry_path, clipped.title, "split");
    } catch (err) {
      status = String(err);
    }
  }

  $effect(() => {
    void refreshFoldersAndTrash();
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
        <ArkIcon name="src-note" size={13} {motionTier} />
        Notes ({notes.length})
      </button>
      <button
        type="button"
        class={["side-tab", sideMode === "trash" && "active"]}
        onclick={() => {
          sideMode = "trash";
          void refreshFoldersAndTrash();
        }}
      >
        <ArkIcon name="ui-trash" size={13} {motionTier} />
        Trash ({trashedNotes.length})
      </button>
    </div>

    {#if sideMode === "active"}
      <div class="tree-toolbar">
        <button
          type="button"
          class="ark-btn"
          style="flex:1;justify-content:center;font-size:11.5px"
          title="Create a new note inside the selected folder"
          onclick={startNewNote}
        >
          <ArkIcon name="ui-plus" size={13} {motionTier} />
          Note
        </button>
        <button
          type="button"
          class="ark-btn"
          style="flex:1;justify-content:center;font-size:11.5px"
          title="Create a new folder or nested subfolder (e.g. a/b)"
          onclick={() => (showNewFolderBox = !showNewFolderBox)}
        >
          <ArkIcon name="nav-vault" size={13} {motionTier} />
          Folder
        </button>
      </div>

      {#if showNewFolderBox}
        <div class="new-folder-box">
          <input
            bind:value={newFolderName}
            onkeydown={(e) => e.key === "Enter" && createNestedFolder()}
            placeholder={activeFolder ? `Subfolder in ${activeFolder}/…` : "e.g. projects/hardware"}
            style="flex:1;font-size:12px"
          />
          <button type="button" class="ark-btn-primary" onclick={createNestedFolder}>
            Create
          </button>
        </div>
      {/if}

      <input
        bind:value={noteSearch}
        placeholder="Filter notes & folders…"
        style="font-size:12px"
      />

      <div class="tree-scroll">
        <button
          type="button"
          class={["root-reset-row", activeFolder === "" && "selected"]}
          onclick={() => (activeFolder = "")}
        >
          <ArkIcon name="nav-library" size={12} {motionTier} />
          <span>Root / All Vault</span>
        </button>

        {#each treeData.branches as branch (branch.path)}
          <FolderTreeNode
            node={branch}
            {activeFolder}
            activeNotePath={currentEntryPath}
            expandedSet={expandedFolders}
            {motionTier}
            onToggleFolder={toggleFolder}
            onSelectFolder={(p) => (activeFolder = p)}
            onSelectNote={selectNote}
            onOpenNoteSplit={(n) =>
              workspaceStore.openDocument("ark:pkg:user.vault", n.entry_path, n.title, "split")}
            onTrashNote={moveToTrash}
            onDeleteFolder={deleteFolder}
          />
        {/each}

        {#each treeData.rootNotes as item (item.entry_path)}
          <div class={["root-note-row", currentEntryPath === item.entry_path && "active"]}>
            <button type="button" class="note-pick" onclick={() => selectNote(item)}>
              <ArkIcon name="src-note" size={13} {motionTier} />
              <span class="n-title">{item.title}</span>
            </button>
            <button
              type="button"
              class="row-del"
              title="Move to Trash"
              onclick={() => moveToTrash(item.entry_path)}
            >
              <ArkIcon name="ui-trash" size={12} motionTier="off" />
            </button>
          </div>
        {/each}

        {#if notes.length === 0 && folders.length === 0}
          <div style="display:grid;justify-items:center;gap:4px;padding:18px 8px">
            <ArkLottie name="special-empty-vault" size={72} loop={false} {motionTier} />
            <span class="empty-msg" style="padding:0">Vault is empty — click + Note to begin.</span>
          </div>
        {/if}
      </div>

      <div class="clip-bar">
        <input
          bind:value={clipUrl}
          onkeydown={(e) => e.key === "Enter" && clipWebPage()}
          placeholder="Clip URL offline (https://…)"
          style="font-size:11.5px"
        />
        <button type="button" class="ark-btn" title="Save Web Page Offline" onclick={clipWebPage}>
          <ArkIcon name="act-clip-web" size={14} {motionTier} />
        </button>
      </div>
    {:else}
      {#if trashedNotes.length > 0}
        <div style="display:flex;justify-content:space-between;align-items:center;font-size:11.5px">
          <span style="color:var(--ark-ink-muted)">Deleted items stay safe here</span>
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

      <div class="tree-scroll">
        {#each trashedNotes as tr}
          <div class="trash-row">
            <div style="flex:1;min-width:0">
              <strong style="display:block;font-size:12px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap">{tr.title}</strong>
              <span class="ark-mono" style="font-size:10px;color:var(--ark-ink-muted)">
                {tr.original_entry_path}
              </span>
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
      <select
        title="Folder location (select to move note)"
        value={noteFolder}
        onchange={(e) =>
          moveCurrentNoteToFolder((e.currentTarget as HTMLSelectElement).value)}
        style="max-width:170px;font-size:12px"
      >
        <option value="">/ (root)</option>
        {#each folders as f}
          <option value={f}>/{f}</option>
        {/each}
      </select>

      <input bind:value={noteSlug} class="ark-mono" placeholder="slug" style="width:130px;font-size:12px" />
      <input bind:value={noteTitle} placeholder="Note Title" style="flex:1;font-weight:650" />

      <button type="button" class="ark-btn-primary" onclick={saveNote}>
        <ArkIcon name="ui-check" size={14} {motionTier} />
        Save
      </button>
      <button
        type="button"
        class="ark-btn"
        title="Open Rendered Reader Side-by-Side (Clickable [[WikiLinks]])"
        onclick={async () => {
          await saveNote();
          if (currentEntryPath) {
            workspaceStore.openDocument(
              "ark:pkg:user.vault",
              currentEntryPath,
              noteTitle,
              "split",
            );
          }
        }}
      >
        <ArkIcon name="ui-sidebar" size={14} {motionTier} />
        Preview
      </button>
    </div>

    <textarea
      bind:value={noteBody}
      class="md-area ark-mono"
      placeholder="Write Markdown notes. Connect any topic or offline article with [[Topic Title]] or [Label](other.md) — click Preview to follow links."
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
    padding: 10px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    overflow: hidden;
  }
  .side-tabs,
  .tree-toolbar,
  .new-folder-box,
  .clip-bar,
  .editor-top {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
  }
  .clip-bar {
    flex-wrap: nowrap;
  }
  .side-tab {
    flex: 1;
    justify-content: center;
    font-size: 11.5px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    padding: 5px 6px;
  }
  .side-tab.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
  .tree-scroll {
    flex: 1;
    overflow-y: auto;
    display: grid;
    align-content: start;
    gap: 2px;
  }
  .root-reset-row {
    width: 100%;
    justify-content: flex-start;
    gap: 6px;
    padding: 4px 8px;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    border-radius: var(--ark-radius-sm);
  }
  .root-reset-row.selected {
    background: color-mix(in srgb, var(--ark-accent) 10%, var(--ark-bg-card));
    color: var(--ark-ink);
    font-weight: 600;
  }
  .root-note-row,
  .trash-row {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 3px 6px;
    border-radius: var(--ark-radius-sm);
  }
  .root-note-row.active {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
  }
  .note-pick {
    flex: 1;
    min-width: 0;
    justify-content: flex-start;
    gap: 6px;
    padding: 3px 4px;
    font-size: 12.2px;
    text-align: left;
  }
  .n-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row-del {
    padding: 3px;
    color: var(--ark-ink-muted);
    opacity: 0.6;
  }
  .row-del:hover {
    color: var(--ark-danger);
    opacity: 1;
  }
  .clip-bar input {
    flex: 1;
    min-width: 0;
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
    line-height: 1.62;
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
      max-height: 230px;
      border-right: 0;
      border-bottom: 1px solid var(--ark-line);
    }
  }
</style>
