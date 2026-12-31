<script lang="ts">
  import { onDestroy } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    BacklinkRecord,
    FusedSearchResult,
    MotionTier,
    SavedNoteSummary,
    TrashedNoteSummary,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";
  import ArkLottie from "../components/ArkLottie.svelte";
  import FolderTreeNode, { type TreeBranch } from "../components/FolderTreeNode.svelte";
  import SidebarResizer from "../components/SidebarResizer.svelte";

  interface Props {
    initialNotePath?: string;
    notes: SavedNoteSummary[];
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { initialNotePath, notes, motionTier, onRefreshEngine }: Props = $props();

  type EditorMode = "edit" | "split" | "read";

  let sideMode = $state<"active" | "trash">("active");
  let editorMode = $state<EditorMode>("split");
  let mobileNotesOpen = $state(false);
  const effectiveEditorMode = $derived<EditorMode>(
    themeStore.isMobile && editorMode === "split" ? "edit" : editorMode,
  );
  let trashedNotes = $state<TrashedNoteSummary[]>([]);
  let folders = $state<string[]>([]);
  let expandedFolders = $state<Set<string>>(new Set(["welcome"]));
  let activeFolder = $state<string>("");
  let noteSearch = $state("");
  let activeTagFilter = $state<string>("");

  const allVaultTags = $derived.by<{ tag: string; count: number }[]>(() => {
    const counts = new Map<string, number>();
    for (const n of notes) {
      for (const t of n.tags ?? []) {
        counts.set(t, (counts.get(t) ?? 0) + 1);
      }
    }
    return Array.from(counts.entries())
      .map(([tag, count]) => ({ tag, count }))
      .sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag));
  });

  let showNewFolderBox = $state(false);
  let newFolderName = $state("");

  let currentEntryPath = $state<string>("");
  let noteFolder = $state<string>("");
  let noteSlug = $state("field-note");
  let slugEditedManually = $state(false);
  let showSlugEdit = $state(false);
  let noteTitle = $state("New Field Note");
  let noteBody = $state(
    "# Key Observations\n\nLink any concept or note using [[Welcome to ARK Ecosystem]].\n\n- [x] Offline-first Markdown studio\n- [ ] Connect related ideas in the Knowledge Graph",
  );
  let isDirty = $state(false);
  let isSaving = $state(false);
  let backlinks = $state<BacklinkRecord[]>([]);

  let showLinkPicker = $state(false);
  let linkFilter = $state("");
  let textareaEl = $state<HTMLTextAreaElement | null>(null);

  let clipUrl = $state("");
  let status = $state<string | null>(null);

  let autoSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let lastLoadedInitialPath = "";
  let sidebarWidth = $state(
    Math.min(500, Math.max(220, Number(typeof localStorage !== "undefined" ? localStorage.getItem("ark.sidebar.vault") : 0) || 280)),
  );
  let didInitialVaultLoad = false;

  onDestroy(() => {
    if (autoSaveTimer) clearTimeout(autoSaveTimer);
  });

  function slugifyTitle(title: string): string {
    const clean = title
      .trim()
      .toLowerCase()
      .replace(/İ/g, "i")
      .replace(/ı/g, "i")
      .replace(/[^a-z0-9а-яё_-]+/gi, "-")
      .replace(/^-+|-+$/g, "");
    return clean || `note-${Date.now().toString(36).slice(-4)}`;
  }

  function extractFolderAndSlug(entryPath: string): { folder: string; slug: string } {
    const clean = entryPath.replace(/^notes\//, "").replace(/^clips\//, "").replace(/\.md$/i, "");
    const lastSlash = clean.lastIndexOf("/");
    if (lastSlash === -1) return { folder: "", slug: clean };
    return { folder: clean.slice(0, lastSlash), slug: clean.slice(lastSlash + 1) };
  }

  const wordStats = $derived.by(() => {
    const trimmed = noteBody.trim();
    const words = trimmed ? trimmed.split(/\s+/).length : 0;
    const mins = Math.max(1, Math.round(words / 200));
    return { words, mins };
  });

  const linkCandidates = $derived.by(() => {
    const q = linkFilter.trim().toLowerCase();
    return notes
      .filter((n) => !q || n.title.toLowerCase().includes(q) || n.entry_path.toLowerCase().includes(q))
      .slice(0, 12);
  });

  function escapeHtml(raw: string): string {
    return raw
      .replace(/&/g, "&amp;")
      .replace(/</g, "&lt;")
      .replace(/>/g, "&gt;")
      .replace(/"/g, "&quot;");
  }

  function renderInlineMarkdown(text: string): string {
    let s = escapeHtml(text);
    // Inline code
    s = s.replace(/`([^`]+)`/g, "<code>$1</code>");
    // Bold & Italic
    s = s.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
    s = s.replace(/\*([^*]+)\*/g, "<em>$1</em>");
    // WikiLinks [[Target|Label]] or [[Target]]
    s = s.replace(/\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/g, (_m, target, label) => {
      const t = String(target).trim();
      const lbl = String(label ?? target).trim();
      return `<a href="#wiki:${encodeURIComponent(t)}" data-ark-wiki="${t}">${lbl}</a>`;
    });
    // Standard Markdown links [Label](url)
    s = s.replace(/\[([^\]]+)\]\(([^)]+)\)/g, (_m, label, href) => {
      const h = String(href).trim();
      return `<a href="${h}" data-ark-href="${h}">${label}</a>`;
    });
    // Geo coordinate badges geo:lat,lon
    s = s.replace(/\bgeo:([+-]?\d+(?:\.\d+)?),([+-]?\d+(?:\.\d+)?)\b/g, (_m, lat, lon) => {
      return `<a href="#geo:${lat},${lon}" class="geo-chip" data-ark-geo="${lat},${lon}">📍 ${lat}, ${lon}</a>`;
    });
    return s;
  }

  const liveRenderedHtml = $derived.by(() => {
    if (editorMode === "edit") return "";
    const lines = noteBody.replace(/\r\n/g, "\n").split("\n");
    const out: string[] = [];
    let inCode = false;
    let codeBuf: string[] = [];
    let inList = false;

    const closeList = () => {
      if (inList) {
        out.push("</ul>");
        inList = false;
      }
    };

    for (const rawLine of lines) {
      if (rawLine.trimStart().startsWith("```")) {
        closeList();
        if (!inCode) {
          inCode = true;
          codeBuf = [];
        } else {
          out.push(`<pre><code>${escapeHtml(codeBuf.join("\n"))}</code></pre>`);
          inCode = false;
        }
        continue;
      }
      if (inCode) {
        codeBuf.push(rawLine);
        continue;
      }

      const trimmed = rawLine.trim();
      if (!trimmed) {
        closeList();
        continue;
      }

      const hMatch = trimmed.match(/^(#{1,4})\s+(.+)$/);
      if (hMatch) {
        closeList();
        const lvl = hMatch[1].length;
        out.push(`<h${lvl}>${renderInlineMarkdown(hMatch[2])}</h${lvl}>`);
        continue;
      }

      if (/^---+$/.test(trimmed)) {
        closeList();
        out.push("<hr />");
        continue;
      }

      if (trimmed.startsWith("> ")) {
        closeList();
        out.push(`<blockquote>${renderInlineMarkdown(trimmed.slice(2))}</blockquote>`);
        continue;
      }

      const taskMatch = trimmed.match(/^[-*]\s+\[([ xX])\]\s+(.+)$/);
      if (taskMatch) {
        if (!inList) {
          out.push('<ul class="md-list">');
          inList = true;
        }
        const checked = taskMatch[1].toLowerCase() === "x";
        out.push(
          `<li class="task-item"><span class="task-box">${checked ? "☑" : "☐"}</span> ${renderInlineMarkdown(taskMatch[2])}</li>`,
        );
        continue;
      }

      const ulMatch = trimmed.match(/^[-*]\s+(.+)$/);
      if (ulMatch) {
        if (!inList) {
          out.push('<ul class="md-list">');
          inList = true;
        }
        out.push(`<li>${renderInlineMarkdown(ulMatch[1])}</li>`);
        continue;
      }

      closeList();
      out.push(`<p>${renderInlineMarkdown(rawLine)}</p>`);
    }

    closeList();
    if (inCode) {
      out.push(`<pre><code>${escapeHtml(codeBuf.join("\n"))}</code></pre>`);
    }
    return out.join("\n");
  });

  // Build recursive folder tree merging explicit empty folders & every note's directory path
  const treeData = $derived.by<{ branches: TreeBranch[]; rootNotes: SavedNoteSummary[] }>(() => {
    const needle = noteSearch.trim().toLowerCase();
    const bySearch = needle
      ? notes.filter(
          (n) =>
            n.title.toLowerCase().includes(needle) ||
            n.entry_path.toLowerCase().includes(needle) ||
            (n.tags ?? []).some((t) => t.includes(needle.replace(/^#/, ""))),
        )
      : notes;
    const visibleNotes = activeTagFilter
      ? bySearch.filter((n) => (n.tags ?? []).includes(activeTagFilter))
      : bySearch;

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

  async function refreshFoldersTrashAndBacklinks() {
    try {
      folders = await invoke<string[]>("list_vault_folders_cmd");
      trashedNotes = await invoke<TrashedNoteSummary[]>("list_vault_trash");
      if (noteTitle.trim()) {
        backlinks = await invoke<BacklinkRecord[]>("get_vault_backlinks", {
          targetRef: noteTitle.trim(),
        });
      } else {
        backlinks = [];
      }
    } catch {}
  }

  function scheduleAutoSave() {
    isDirty = true;
    if (!currentEntryPath && !slugEditedManually) {
      noteSlug = slugifyTitle(noteTitle);
    }
    if (autoSaveTimer) clearTimeout(autoSaveTimer);
    autoSaveTimer = setTimeout(() => {
      if (isDirty && noteTitle.trim()) {
        void saveNote(true);
      }
    }, 1250);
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
      await refreshFoldersTrashAndBacklinks();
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
      await refreshFoldersTrashAndBacklinks();
      status = `Deleted folder "${folderPath}" (${movedCount} note(s) moved safely to Trash).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function selectNote(item: SavedNoteSummary) {
    if (autoSaveTimer) {
      clearTimeout(autoSaveTimer);
      autoSaveTimer = null;
    }
    if (isDirty && currentEntryPath && noteTitle.trim()) {
      await saveNote(true);
    }
    currentEntryPath = item.entry_path;
    const parsed = extractFolderAndSlug(item.entry_path);
    noteFolder = item.entry_path.startsWith("clips/") ? "clips" : parsed.folder;
    noteSlug = parsed.slug;
    slugEditedManually = true;
    showSlugEdit = false;
    noteTitle = item.title;
    isDirty = false;
    try {
      noteBody = await invoke<string>("read_vault_note_raw", { entryPath: item.entry_path });
      backlinks = await invoke<BacklinkRecord[]>("get_vault_backlinks", {
        targetRef: item.title,
      });
      status = null;
    } catch (err) {
      status = String(err);
    }
  }

  async function startNewNote() {
    if (isDirty && noteTitle.trim()) {
      await saveNote(true);
    }
    sideMode = "active";
    if (editorMode === "read") editorMode = "split";
    currentEntryPath = "";
    noteFolder = activeFolder;
    noteTitle = "Untitled Note";
    noteSlug = slugifyTitle(noteTitle);
    slugEditedManually = false;
    showSlugEdit = false;
    noteBody = "";
    isDirty = true;
    backlinks = [];
    status = activeFolder ? `New note inside /${activeFolder}` : "New note ready — start typing";
    setTimeout(() => textareaEl?.focus(), 20);
  }

  async function saveNote(silent = false) {
    if (!noteTitle.trim()) return;
    if (autoSaveTimer) {
      clearTimeout(autoSaveTimer);
      autoSaveTimer = null;
    }
    isSaving = true;
    const cleanSlug = (noteSlug.trim() || slugifyTitle(noteTitle)).replace(/^\/+|\/+$/g, "");
    noteSlug = cleanSlug;
    const relPath = noteFolder ? `${noteFolder}/${cleanSlug}` : cleanSlug;
    try {
      const saved = await invoke<SavedNoteSummary>("save_vault_note", {
        noteRelPath: relPath,
        title: noteTitle.trim(),
        markdownBody: noteBody,
      });
      currentEntryPath = saved.entry_path;
      slugEditedManually = true;
      isDirty = false;
      await onRefreshEngine();
      await refreshFoldersTrashAndBacklinks();
      if (!silent) {
        status = `Saved & indexed "${saved.entry_path}"`;
      }
    } catch (err) {
      status = String(err);
    } finally {
      isSaving = false;
    }
  }

  function printCurrentNote() {
    const prevMode = editorMode;
    if (effectiveEditorMode === "edit") {
      editorMode = "read";
      requestAnimationFrame(() => {
        requestAnimationFrame(() => {
          window.print();
          editorMode = prevMode;
        });
      });
      return;
    }
    window.print();
  }

  function insertFormatting(prefix: string, suffix = "", placeholder = "text") {
    if (!textareaEl) {
      noteBody = `${noteBody}${prefix}${placeholder}${suffix}`;
      scheduleAutoSave();
      return;
    }
    const start = textareaEl.selectionStart ?? noteBody.length;
    const end = textareaEl.selectionEnd ?? noteBody.length;
    const selected = noteBody.slice(start, end) || placeholder;
    noteBody = `${noteBody.slice(0, start)}${prefix}${selected}${suffix}${noteBody.slice(end)}`;
    scheduleAutoSave();
    const cursorStart = start + prefix.length;
    const cursorEnd = cursorStart + selected.length;
    queueMicrotask(() => {
      textareaEl?.focus();
      textareaEl?.setSelectionRange(cursorStart, cursorEnd);
    });
  }

  function insertWikiLink(targetTitle: string) {
    showLinkPicker = false;
    linkFilter = "";
    insertFormatting("[[", "]]", targetTitle);
  }

  function foldName(s: string): string {
    return s
      .trim()
      .replace(/_/g, " ")
      .replace(/\.md$/i, "")
      .replace(/İ/g, "i")
      .replace(/ı/g, "i")
      .toLowerCase();
  }

  async function handlePreviewClick(e: MouseEvent) {
    const anchor = (e.target as HTMLElement | null)?.closest("a");
    if (!anchor) return;
    e.preventDefault();

    const geo = anchor.getAttribute("data-ark-geo");
    if (geo) {
      workspaceStore.openView("atlas", { inSplit: e.shiftKey ? "row" : undefined });
      return;
    }

    const wiki = anchor.getAttribute("data-ark-wiki");
    const rawHref = anchor.getAttribute("data-ark-href") ?? "";
    const targetRaw = (wiki ?? rawHref).trim();
    if (!targetRaw) return;

    if (/^https?:\/\//i.test(targetRaw)) {
      await navigator.clipboard.writeText(targetRaw).catch(() => {});
      status = `Copied URL to clipboard: ${targetRaw}`;
      return;
    }

    const decoded = decodeURIComponent(targetRaw).replace(/_/g, " ").trim();
    const needle = foldName(decoded);
    const baseNeedle = needle.split("/").pop() ?? needle;

    const matchedNote = notes.find((n) => {
      const tFold = foldName(n.title);
      const pFold = foldName(n.entry_path);
      const bFold = pFold.split("/").pop() ?? pFold;
      return tFold === needle || pFold === needle || bFold === baseNeedle;
    });

    if (matchedNote) {
      if (e.shiftKey) {
        workspaceStore.openDocument("ark:pkg:user.vault", matchedNote.entry_path, matchedNote.title, "split");
      } else {
        await selectNote(matchedNote);
      }
      return;
    }

    // Check mounted offline archives (ZIM, EPUB, PDF)
    try {
      const hits = await invoke<FusedSearchResult[]>("search_knowledge", {
        text: decoded,
        mode: "hybrid",
        limit: 4,
      });
      if (hits.length > 0) {
        const best = hits.find((h) => foldName(h.title) === needle) ?? hits[0];
        workspaceStore.openDocument(best.package_id, best.entry_path, best.title, "split");
        return;
      }
    } catch {}

    // Auto-create new Vault note for [[New Concept]]!
    if (wiki && decoded.length > 0) {
      if (isDirty && noteTitle.trim()) await saveNote(true);
      const slug = slugifyTitle(decoded);
      const rel = noteFolder ? `${noteFolder}/${slug}` : slug;
      try {
        const created = await invoke<SavedNoteSummary>("save_vault_note", {
          noteRelPath: rel,
          title: decoded,
          markdownBody: `# ${decoded}\n\nConnected from [[${noteTitle}]].\n`,
        });
        await onRefreshEngine();
        await selectNote(created);
        status = `Created & opened linked note "${decoded}"`;
      } catch (err) {
        status = String(err);
      }
    }
  }

  async function moveCurrentNoteToFolder(targetFolder: string) {
    noteFolder = targetFolder;
    if (!currentEntryPath || currentEntryPath.startsWith("clips/")) {
      scheduleAutoSave();
      return;
    }
    const cleanSlug = (noteSlug.trim() || slugifyTitle(noteTitle)).replace(/^\/+|\/+$/g, "");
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
      await refreshFoldersTrashAndBacklinks();
      status = `Moved note to "${moved.entry_path}"`;
    } catch (err) {
      status = String(err);
    }
  }

  async function moveToTrash(entryPath: string) {
    if (
      themeStore.config.confirmBeforeTrash &&
      typeof window !== "undefined" &&
      !window.confirm(`Move "${entryPath}" to Trash?`)
    ) {
      return;
    }
    try {
      await invoke("delete_vault_note", { entryPath });
      if (currentEntryPath === entryPath) {
        currentEntryPath = "";
        isDirty = false;
      }
      await onRefreshEngine();
      await refreshFoldersTrashAndBacklinks();
      status = `Moved "${entryPath}" to Trash (restorable anytime).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function restoreFromTrash(trashId: string) {
    try {
      const restored = await invoke<SavedNoteSummary>("restore_vault_trash_item", { trashId });
      await onRefreshEngine();
      await refreshFoldersTrashAndBacklinks();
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
      await refreshFoldersTrashAndBacklinks();
      status = "Permanently deleted item from Trash.";
    } catch (err) {
      status = String(err);
    }
  }

  async function emptyAllTrash() {
    try {
      const count = await invoke<number>("empty_vault_trash_cmd");
      await refreshFoldersTrashAndBacklinks();
      status = `Emptied Trash (${count} item(s) permanently removed).`;
    } catch (err) {
      status = String(err);
    }
  }

  async function clipWebPage() {
    if (!clipUrl.trim()) return;
    status = "Fetching & sanitizing web article for offline Vault…";
    try {
      const clipped = await invoke<SavedNoteSummary>("clip_web_url", {
        url: clipUrl.trim(),
      });
      clipUrl = "";
      await onRefreshEngine();
      await refreshFoldersTrashAndBacklinks();
      status = `Clipped "${clipped.title}" offline`;
      const found = notes.find((n) => n.entry_path === clipped.entry_path) ?? clipped;
      await selectNote(found);
    } catch (err) {
      status = String(err);
    }
  }

  function handleEditorKeydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "s") {
      e.preventDefault();
      void saveNote(false);
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "b") {
      e.preventDefault();
      insertFormatting("**", "**", "bold");
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "i") {
      e.preventDefault();
      insertFormatting("*", "*", "italic");
    }
  }

  $effect(() => {
    if (!didInitialVaultLoad) {
      didInitialVaultLoad = true;
      void refreshFoldersTrashAndBacklinks();
    }
    if (initialNotePath && initialNotePath !== lastLoadedInitialPath) {
      const match = notes.find((n) => n.entry_path === initialNotePath);
      if (match) {
        lastLoadedInitialPath = initialNotePath;
        void selectNote(match);
      }
    } else if (!currentEntryPath && notes.length > 0 && !isDirty && noteTitle === "New Field Note") {
      void selectNote(notes[0]);
    }
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class={["vault-layout", themeStore.isMobile && "is-mobile"]}
  style="--sidebar-w: {sidebarWidth}px;"
  onkeydown={handleEditorKeydown}
>
  {#if themeStore.isMobile && mobileNotesOpen}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div class="drawer-backdrop" onclick={() => (mobileNotesOpen = false)}></div>
  {/if}

  <aside class={["notes-sidebar", themeStore.isMobile && "mobile-drawer", mobileNotesOpen && "open"]}>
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
          void refreshFoldersTrashAndBacklinks();
        }}
      >
        <ArkIcon name="ui-trash" size={13} {motionTier} />
        Trash ({trashedNotes.length})
      </button>
      {#if themeStore.isMobile}
        <button
          type="button"
          class="side-tab"
          style="flex:0 0 auto;padding:5px 7px"
          aria-label="Close notes drawer"
          onclick={() => (mobileNotesOpen = false)}
        >
          <ArkIcon name="ui-close" size={13} motionTier="off" />
        </button>
      {/if}
    </div>

    {#if sideMode === "active"}
      <div class="tree-toolbar">
        <button
          type="button"
          class="ark-btn-primary"
          style="flex:1;justify-content:center;font-size:11.5px"
          title="Create a new note inside the selected folder"
          onclick={() => {
            mobileNotesOpen = false;
            void startNewNote();
          }}
        >
          <ArkIcon name="ui-plus" size={13} {motionTier} />
          New Note
        </button>
        <button
          type="button"
          class="ark-btn"
          style="flex:1;justify-content:center;font-size:11.5px"
          title="Create a new folder or nested subfolder (e.g. projects/hardware)"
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
        placeholder="Filter notes, folders, or #tags…"
        style="font-size:12px"
      />

      {#if allVaultTags.length > 0}
        <div class="vault-tag-bar">
          {#each allVaultTags.slice(0, 14) as tg (tg.tag)}
            <button
              type="button"
              class={["v-tag-chip ark-mono", activeTagFilter === tg.tag && "active"]}
              title="Filter notes by #{tg.tag} (click again to clear)"
              onclick={() => (activeTagFilter = activeTagFilter === tg.tag ? "" : tg.tag)}
            >
              #{tg.tag}
              <span>{tg.count}</span>
            </button>
          {/each}
        </div>
      {/if}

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
            onSelectNote={(n) => {
              mobileNotesOpen = false;
              void selectNote(n);
            }}
            onOpenNoteSplit={(n) =>
              workspaceStore.openDocument(
                "ark:pkg:user.vault",
                n.entry_path,
                n.title,
                themeStore.isMobile ? "current" : "split",
              )}
            onTrashNote={moveToTrash}
            onDeleteFolder={deleteFolder}
          />
        {/each}

        {#each treeData.rootNotes as item (item.entry_path)}
          <div
            class={["root-note-row", currentEntryPath === item.entry_path && "active"]}
            data-ark-ctx-kind="note"
            data-ark-entry={item.entry_path}
            data-ark-title={item.title}
          >
            <button
              type="button"
              class="note-pick"
              onclick={() => {
                mobileNotesOpen = false;
                void selectNote(item);
              }}
            >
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
            <span class="empty-msg" style="padding:0">Vault is empty — click + New Note to begin.</span>
          </div>
        {/if}
      </div>

      <div class="clip-bar">
        <input
          bind:value={clipUrl}
          onkeydown={(e) => e.key === "Enter" && clipWebPage()}
          placeholder="Clip web article offline (https://…)"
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

  {#if !themeStore.isMobile}
    <SidebarResizer
      width={sidebarWidth}
      minWidth={220}
      maxWidth={500}
      defaultWidth={280}
      storageKey="ark.sidebar.vault"
      label="Resize notes sidebar"
      onResize={(w) => (sidebarWidth = w)}
    />
  {/if}

  <section class="editor-pane">
    <div class="editor-top">
      {#if themeStore.isMobile}
        <button
          type="button"
          class="ark-btn"
          style="padding:5px 8px;font-size:12px"
          title="Browse Notes & Folders"
          onclick={() => (mobileNotesOpen = !mobileNotesOpen)}
        >
          <ArkIcon name="ui-sidebar" size={14} {motionTier} />
          Notes
        </button>
      {:else}
        <select
          title="Folder location (select to move note)"
          value={noteFolder}
          onchange={(e) =>
            moveCurrentNoteToFolder((e.currentTarget as HTMLSelectElement).value)}
          style="max-width:155px;font-size:12px"
        >
          <option value="">/ (root)</option>
          {#each folders as f}
            <option value={f}>/{f}</option>
          {/each}
        </select>
      {/if}

      <input
        bind:value={noteTitle}
        oninput={scheduleAutoSave}
        placeholder="Note Title…"
        class="title-input"
      />

      <div class="mode-seg" role="group" aria-label="Editor View Mode">
        {#each (themeStore.isMobile
          ? [
              { id: "edit", label: "Edit" },
              { id: "read", label: "Read" },
            ]
          : [
              { id: "edit", label: "Edit" },
              { id: "split", label: "Split" },
              { id: "read", label: "Read" },
            ]) as m}
          <button
            type="button"
            class={["seg-btn", effectiveEditorMode === m.id && "active"]}
            onclick={() => (editorMode = m.id as EditorMode)}
          >
            {m.label}
          </button>
        {/each}
      </div>

      {#if !themeStore.isMobile}
        <span class={["save-indicator", isDirty && "dirty"]}>
          {#if isSaving}
            Saving…
          {:else if isDirty}
            ● Unsaved
          {:else}
            ✓ Saved
          {/if}
        </span>
      {/if}

      <button
        type="button"
        class="ark-btn-primary"
        title="Save Now (Ctrl+S)"
        onclick={() => void saveNote(false)}
      >
        <ArkIcon name="ui-check" size={14} {motionTier} />
        {#if !themeStore.isMobile}Save{/if}
      </button>

      <button
        type="button"
        class="ark-btn"
        title="Print or Save Note as Clean PDF"
        onclick={printCurrentNote}
      >
        <ArkIcon name="act-export" size={14} {motionTier} />
      </button>

      {#if !themeStore.isMobile}
        <button
          type="button"
          class="ark-btn"
          title="Open Full Reader Pane Side-by-Side"
          onclick={async () => {
            await saveNote(true);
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
        </button>
      {/if}
    </div>

    {#if effectiveEditorMode !== "read"}
      <div class="fmt-bar">
        <button type="button" title="Heading 1" onclick={() => insertFormatting("# ", "", "Heading")}>H1</button>
        <button type="button" title="Heading 2" onclick={() => insertFormatting("## ", "", "Section")}>H2</button>
        <button type="button" title="Bold (Ctrl+B)" onclick={() => insertFormatting("**", "**", "bold")}><b>B</b></button>
        <button type="button" title="Italic (Ctrl+I)" onclick={() => insertFormatting("*", "*", "italic")}><i>I</i></button>
        <button type="button" title="Checklist Task" onclick={() => insertFormatting("- [ ] ", "", "Task item")}>☑ Task</button>
        <button type="button" title="Inline Code" onclick={() => insertFormatting("`", "`", "code")}>Code</button>
        <button type="button" title="Blockquote" onclick={() => insertFormatting("> ", "", "Quote")}>Quote</button>

        <div class="link-picker-wrap">
          <button
            type="button"
            class={[showLinkPicker && "active"]}
            title="Insert [[WikiLink]] to another note or concept"
            onclick={() => (showLinkPicker = !showLinkPicker)}
          >
            [[Link]]
          </button>

          {#if showLinkPicker}
            <div class="link-popover">
              <input
                bind:value={linkFilter}
                placeholder="Link to existing or new topic…"
                onkeydown={(e) => {
                  if (e.key === "Enter" && linkFilter.trim()) {
                    e.preventDefault();
                    insertWikiLink(linkFilter.trim());
                  } else if (e.key === "Escape") {
                    showLinkPicker = false;
                  }
                }}
              />
              <div class="link-list">
                {#each linkCandidates as cand}
                  <button type="button" onclick={() => insertWikiLink(cand.title)}>
                    <ArkIcon name="src-note" size={12} motionTier="off" />
                    <span>{cand.title}</span>
                  </button>
                {/each}
                {#if linkFilter.trim()}
                  <button type="button" onclick={() => insertWikiLink(linkFilter.trim())}>
                    <ArkIcon name="ui-plus" size={12} motionTier="off" />
                    <span>Link new topic "<b>{linkFilter.trim()}</b>"</span>
                  </button>
                {/if}
              </div>
            </div>
          {/if}
        </div>

        <button
          type="button"
          title="Insert Spatial Geo Coordinate Tag"
          onclick={() => insertFormatting("geo:", "", "51.4769,0.0005")}
        >
          📍 Geo
        </button>

        <div style="flex:1"></div>

        {#if showSlugEdit}
          <input
            bind:value={noteSlug}
            oninput={() => {
              slugEditedManually = true;
              scheduleAutoSave();
            }}
            onkeydown={(e) => e.key === "Enter" && (showSlugEdit = false)}
            class="ark-mono slug-mini"
            placeholder="file-slug"
          />
        {:else}
          <button
            type="button"
            class="path-pill ark-mono"
            title="Click to customize filename slug"
            onclick={() => (showSlugEdit = true)}
          >
            /{noteFolder ? `${noteFolder}/` : ""}{noteSlug}.md
          </button>
        {/if}
      </div>
    {/if}

    <div class={["studio-stage", `mode-${effectiveEditorMode}`]}>
      {#if effectiveEditorMode !== "read"}
        <textarea
          bind:this={textareaEl}
          bind:value={noteBody}
          oninput={scheduleAutoSave}
          class="md-area ark-mono"
          placeholder="Write Markdown notes. Connect any topic or offline article with [[Topic Title]] or [Label](other.md)!"
        ></textarea>
      {/if}

      {#if effectiveEditorMode !== "edit"}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div class="live-preview" onclick={handlePreviewClick}>
          <h1 class="preview-title">{noteTitle || "Untitled Note"}</h1>
          <div class="preview-html">{@html liveRenderedHtml}</div>

          {#if backlinks.length > 0}
            <div class="backlinks-box">
              <span class="bl-cap">Linked From ({backlinks.length})</span>
              <div class="bl-chips">
                {#each backlinks as bl}
                  <button
                    type="button"
                    class="ark-btn"
                    style="font-size:11.5px;padding:3px 9px"
                    onclick={() => {
                      const target = notes.find((n) => n.entry_path === bl.source_entry_path);
                      if (target) void selectNote(target);
                    }}
                  >
                    <ArkIcon name="src-note" size={12} {motionTier} />
                    {bl.source_title}
                  </button>
                {/each}
              </div>
            </div>
          {/if}
        </div>
      {/if}
    </div>

    <footer class="editor-foot">
      <span class="ark-mono">{wordStats.words} words · ~{wordStats.mins} min read</span>
      {#if status}
        <span class="status-msg">{status}</span>
      {:else}
        <span class="status-msg">Auto-save active · Ctrl+S to save · Click any [[WikiLink]] in preview to jump</span>
      {/if}
      {#if currentEntryPath}
        <button
          type="button"
          class="foot-graph-btn"
          title="Explore this note in the Knowledge Graph"
          onclick={() =>
            workspaceStore.openView("library", {
              subTab: "graph",
              initialQuery: noteTitle,
              inSplit: "row",
            })}
        >
          <ArkIcon name="act-graph-jump" size={13} {motionTier} />
          View in Graph
        </button>
      {/if}
    </footer>
  </section>
</div>

<style>
  .vault-layout {
    height: 100%;
    display: flex;
    overflow: hidden;
  }
  .notes-sidebar {
    width: var(--sidebar-w, 280px);
    min-width: 0;
    flex-shrink: 0;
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
    gap: 6px;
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
    flex: 1;
    padding: 10px 14px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    overflow: hidden;
    min-width: 0;
  }
  .title-input {
    flex: 1;
    min-width: 150px;
    font-weight: 680;
    font-size: 14px;
  }
  .mode-seg {
    display: inline-flex;
    padding: 2px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .seg-btn {
    padding: 3px 10px;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    border-radius: calc(var(--ark-radius-sm) - 2px);
  }
  .seg-btn.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .save-indicator {
    font-size: 11.5px;
    color: var(--ark-ok);
    font-weight: 600;
    padding: 0 4px;
    white-space: nowrap;
  }
  .save-indicator.dirty {
    color: var(--ark-warn);
  }
  .fmt-bar {
    display: flex;
    align-items: center;
    gap: 3px;
    flex-wrap: wrap;
    padding: 4px 6px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .fmt-bar > button,
  .link-picker-wrap > button {
    padding: 3px 8px;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .fmt-bar > button:hover,
  .link-picker-wrap > button:hover,
  .link-picker-wrap > button.active {
    color: var(--ark-ink);
    background: var(--ark-bg-card);
  }
  .link-picker-wrap {
    position: relative;
  }
  .link-popover {
    position: absolute;
    top: calc(100% + 5px);
    left: 0;
    width: 250px;
    padding: 8px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.24);
    z-index: 35;
    display: grid;
    gap: 6px;
  }
  .link-popover input {
    font-size: 12px;
    width: 100%;
  }
  .link-list {
    max-height: 170px;
    overflow-y: auto;
    display: grid;
    gap: 2px;
  }
  .link-list button {
    width: 100%;
    justify-content: flex-start;
    font-size: 12px;
    padding: 4px 7px;
    text-align: left;
  }
  .path-pill {
    font-size: 11px;
    color: var(--ark-ink-muted);
    padding: 2px 7px;
  }
  .slug-mini {
    width: 135px;
    font-size: 11.5px;
    padding: 2px 7px;
  }
  .studio-stage {
    flex: 1;
    min-height: 0;
    display: grid;
    gap: 10px;
    overflow: hidden;
  }
  .studio-stage.mode-split {
    grid-template-columns: 1fr 1fr;
  }
  .studio-stage.mode-edit,
  .studio-stage.mode-read {
    grid-template-columns: 1fr;
  }
  .md-area {
    width: 100%;
    height: 100%;
    resize: none;
    padding: 14px;
    line-height: 1.62;
    font-size: 13.5px;
  }
  .live-preview {
    height: 100%;
    overflow-y: auto;
    padding: 18px 22px 28px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    font-family: var(--ark-reader-font);
    font-size: 14.5px;
    line-height: 1.66;
  }
  .preview-title {
    margin: 0 0 12px;
    font-size: 1.55em;
    line-height: 1.22;
    border-bottom: 1px solid var(--ark-line);
    padding-bottom: 8px;
  }
  .preview-html :global(h1),
  .preview-html :global(h2),
  .preview-html :global(h3) {
    margin: 0.9em 0 0.4em;
    line-height: 1.28;
  }
  .preview-html :global(p) {
    margin: 0.55em 0;
  }
  .preview-html :global(a) {
    color: var(--ark-accent);
    font-weight: 600;
    text-decoration: underline;
    text-underline-offset: 3px;
    cursor: pointer;
  }
  .preview-html :global(a[data-ark-wiki])::before {
    content: "[[";
    opacity: 0.4;
    font-weight: 400;
  }
  .preview-html :global(a[data-ark-wiki])::after {
    content: "]]";
    opacity: 0.4;
    font-weight: 400;
  }
  .preview-html :global(.geo-chip) {
    display: inline-block;
    padding: 1px 7px;
    border-radius: 99px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    text-decoration: none;
    font-size: 12px;
  }
  .preview-html :global(code) {
    font-family: var(--ark-mono);
    font-size: 0.9em;
    background: var(--ark-bg-elev);
    padding: 1px 5px;
    border-radius: 4px;
  }
  .preview-html :global(pre) {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 10px 12px;
    overflow-x: auto;
  }
  .preview-html :global(blockquote) {
    margin: 0.7em 0;
    padding: 4px 12px;
    border-left: 3px solid var(--ark-line-strong);
    color: var(--ark-ink-muted);
  }
  .preview-html :global(ul.md-list) {
    margin: 0.5em 0;
    padding-left: 20px;
  }
  .preview-html :global(li.task-item) {
    list-style: none;
    margin-left: -16px;
  }
  .backlinks-box {
    margin-top: 22px;
    padding-top: 12px;
    border-top: 1px dashed var(--ark-line-strong);
    display: grid;
    gap: 7px;
  }
  .bl-cap {
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--ark-ink-muted);
  }
  .bl-chips {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }
  .editor-foot {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    padding-top: 2px;
  }
  .status-msg {
    flex: 1;
    text-align: center;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .foot-graph-btn {
    padding: 2px 8px;
    font-size: 11.5px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
  }
  .vault-tag-bar {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    max-height: 56px;
    overflow-y: auto;
  }
  .v-tag-chip {
    font-size: 10.5px;
    padding: 2px 7px;
    border-radius: 99px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
    gap: 4px;
  }
  .v-tag-chip span {
    opacity: 0.65;
    font-size: 9.5px;
  }
  .v-tag-chip.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    border-color: var(--ark-accent);
    font-weight: 600;
  }
  @media (max-width: 820px) {
    .vault-layout:not(.is-mobile) {
      flex-direction: column;
    }
    .vault-layout:not(.is-mobile) .notes-sidebar {
      width: 100%;
      max-height: 220px;
      border-bottom: 1px solid var(--ark-line);
    }
    .studio-stage.mode-split {
      grid-template-columns: 1fr;
    }
  }
  .vault-layout.is-mobile {
    position: relative;
  }
  .drawer-backdrop {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.38);
    z-index: 24;
  }
  .notes-sidebar.mobile-drawer {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    width: min(300px, 86vw);
    max-height: none;
    z-index: 25;
    border-right: 1px solid var(--ark-line-strong);
    box-shadow: 16px 0 38px rgba(0, 0, 0, 0.28);
    transform: translateX(-104%);
    transition: transform 0.18s ease;
  }
  .notes-sidebar.mobile-drawer.open {
    transform: translateX(0);
  }
</style>
