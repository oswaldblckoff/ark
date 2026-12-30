<script lang="ts">
  import type { MotionTier, SavedNoteSummary } from "../lib/types";
  import ArkIcon from "./ArkIcon.svelte";
  import FolderTreeNode from "./FolderTreeNode.svelte";

  export interface TreeBranch {
    path: string;
    name: string;
    children: TreeBranch[];
    notes: SavedNoteSummary[];
  }

  interface Props {
    node: TreeBranch;
    depth?: number;
    activeFolder: string;
    activeNotePath: string;
    expandedSet: Set<string>;
    motionTier: MotionTier;
    onToggleFolder: (folderPath: string) => void;
    onSelectFolder: (folderPath: string) => void;
    onSelectNote: (note: SavedNoteSummary) => void;
    onOpenNoteSplit: (note: SavedNoteSummary) => void;
    onTrashNote: (entryPath: string) => void;
    onDeleteFolder: (folderPath: string) => void;
  }

  let {
    node,
    depth = 0,
    activeFolder,
    activeNotePath,
    expandedSet,
    motionTier,
    onToggleFolder,
    onSelectFolder,
    onSelectNote,
    onOpenNoteSplit,
    onTrashNote,
    onDeleteFolder,
  }: Props = $props();

  const isExpanded = $derived(expandedSet.has(node.path));
</script>

<div class="branch-wrap">
  <div
    class={["folder-row", activeFolder === node.path && "selected"]}
    style="padding-left: {6 + depth * 13}px"
  >
    <button
      type="button"
      class="chev-btn"
      title={isExpanded ? "Collapse folder" : "Expand folder"}
      onclick={() => onToggleFolder(node.path)}
    >
      <ArkIcon
        name={isExpanded ? "ui-chevron-down" : "ui-chevron-right"}
        size={12}
        motionTier="off"
      />
    </button>

    <button
      type="button"
      class="folder-pick"
      onclick={() => {
        onSelectFolder(node.path);
        if (!isExpanded) onToggleFolder(node.path);
      }}
    >
      <ArkIcon name="nav-vault" size={13} {motionTier} />
      <span class="f-name">{node.name}</span>
      <span class="f-count ark-mono">{node.notes.length}</span>
    </button>

    <button
      type="button"
      class="row-del"
      title="Delete folder (moves notes safely to Trash)"
      onclick={() => onDeleteFolder(node.path)}
    >
      <ArkIcon name="ui-trash" size={12} motionTier="off" />
    </button>
  </div>

  {#if isExpanded}
    {#each node.children as child (child.path)}
      <FolderTreeNode
        node={child}
        depth={depth + 1}
        {activeFolder}
        {activeNotePath}
        {expandedSet}
        {motionTier}
        {onToggleFolder}
        {onSelectFolder}
        {onSelectNote}
        {onOpenNoteSplit}
        {onTrashNote}
        {onDeleteFolder}
      />
    {/each}

    {#each node.notes as item (item.entry_path)}
      <div
        class={["note-item-row", activeNotePath === item.entry_path && "active"]}
        style="padding-left: {22 + depth * 13}px"
        data-ark-ctx-kind="note"
        data-ark-entry={item.entry_path}
        data-ark-title={item.title}
      >
        <button type="button" class="note-pick" onclick={() => onSelectNote(item)}>
          <ArkIcon
            name={item.kind === "clip" ? "src-webclip" : "src-note"}
            size={13}
            {motionTier}
          />
          <span class="n-title">{item.title}</span>
        </button>

        <button
          type="button"
          class="row-act"
          title="Open rendered note side-by-side"
          onclick={() => onOpenNoteSplit(item)}
        >
          <ArkIcon name="src-book" size={12} motionTier="off" />
        </button>
        <button
          type="button"
          class="row-del"
          title="Move note to Trash"
          onclick={() => onTrashNote(item.entry_path)}
        >
          <ArkIcon name="ui-trash" size={12} motionTier="off" />
        </button>
      </div>
    {/each}
  {/if}
</div>

<style>
  .branch-wrap {
    display: grid;
    gap: 1px;
  }
  .folder-row,
  .note-item-row {
    display: flex;
    align-items: center;
    gap: 2px;
    padding-right: 4px;
    border-radius: var(--ark-radius-sm);
    min-height: 28px;
  }
  .folder-row:hover,
  .note-item-row:hover {
    background: color-mix(in srgb, var(--ark-ink) 5%, transparent);
  }
  .folder-row.selected {
    background: color-mix(in srgb, var(--ark-accent) 11%, var(--ark-bg-card));
  }
  .note-item-row.active {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
  }
  .chev-btn {
    padding: 3px;
    color: var(--ark-ink-muted);
  }
  .folder-pick,
  .note-pick {
    flex: 1;
    min-width: 0;
    justify-content: flex-start;
    gap: 6px;
    padding: 3px 4px;
    font-size: 12.2px;
    text-align: left;
  }
  .f-name {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: 1;
  }
  .f-count {
    font-size: 10px;
    color: var(--ark-ink-muted);
  }
  .n-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    flex: 1;
  }
  .row-act,
  .row-del {
    padding: 3px;
    opacity: 0;
    color: var(--ark-ink-muted);
  }
  .folder-row:hover .row-del,
  .note-item-row:hover .row-act,
  .note-item-row:hover .row-del,
  .note-item-row.active .row-act {
    opacity: 0.72;
  }
  .row-del:hover {
    color: var(--ark-danger);
    opacity: 1 !important;
  }
</style>
