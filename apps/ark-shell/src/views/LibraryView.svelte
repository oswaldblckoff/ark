<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import GraphCanvas, { type GraphNode, type GraphSubgraph } from "../GraphCanvas.svelte";
  import { pickDirectory, pickOpenFile } from "../lib/dialogs";
  import { themeStore } from "../lib/theme.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type {
    AnnotationRecord,
    EntrySummary,
    FusedSearchResult,
    InstalledPackageRecord,
    MotionTier,
    PathStep,
    RandomArticleHit,
    SearchMode,
  } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";
  import ArkLottie from "../components/ArkLottie.svelte";
  import SidebarResizer from "../components/SidebarResizer.svelte";

  interface Props {
    packages: InstalledPackageRecord[];
    initialSubTab?: "documents" | "graph";
    initialQuery?: string;
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let {
    packages,
    initialSubTab = "documents",
    initialQuery = "",
    motionTier,
    onRefreshEngine,
  }: Props = $props();

  let subTab = $state<"documents" | "saved" | "graph">("documents");
  let savedAnnotations = $state<AnnotationRecord[]>([]);
  let sidebarWidth = $state(
    Math.min(520, Math.max(210, Number(typeof localStorage !== "undefined" ? localStorage.getItem("ark.sidebar.library") : 0) || 270)),
  );
  let searchTimer: ReturnType<typeof setTimeout> | null = null;
  let searchSeq = 0;

  // --- Documents & Full-Text Search State ---
  let query = $state("");
  let dirFilter = $state("");
  let searchMode = $state<SearchMode>("hybrid");
  let sourceScope = $state<"all" | "notes" | "archives">("all");
  let searchAllSources = $state<boolean>(themeStore.config.defaultSearchScope !== "selected");
  let mobileSourcesOpen = $state(false);
  let results = $state<FusedSearchResult[]>([]);
  let selectedPkgId = $state<string>("");
  let entries = $state<EntrySummary[]>([]);
  let entryOffset = $state(0);
  let hasMoreEntries = $state(false);
  const PAGE_SIZE = 80;

  let showMountBar = $state(false);
  let mountId = $state("local.archive");
  let mountPath = $state("");
  let busyMsg = $state<string | null>(null);

  // --- Living Knowledge Graph State (Integrated Companion Feature of Library) ---
  let centerQuery = $state("");
  let includeCandidates = $state(true);
  let graphMaxNodes = $state<number>(
    Math.min(
      500,
      Math.max(
        40,
        Number(
          typeof localStorage !== "undefined" ? localStorage.getItem("ark.graph.maxNodes") : 0,
        ) || 220,
      ),
    ),
  );
  let graphScope = $state<"all" | "notes" | "archives">("all");
  let subgraph = $state<GraphSubgraph | null>(null);
  let graphSuggestions = $state<GraphNode[]>([]);
  let showGraphSuggest = $state(false);
  let activeSuggestIdx = $state(0);
  let fromConcept = $state("");
  let toConcept = $state("");
  let pathSteps = $state<PathStep[]>([]);
  let graphStatus = $state<string | null>(null);
  let lastAppliedInitialSubTab = "";
  let lastAppliedInitialQuery = "";

  const visiblePackages = $derived(
    packages.filter((p) => {
      if (sourceScope === "notes") return p.id === "ark:pkg:user.vault";
      if (sourceScope === "archives") return p.id !== "ark:pkg:user.vault";
      return true;
    }),
  );

  const filteredEntries = $derived.by(() => {
    const clean = entries.filter((e) => !e.is_redirect);
    const needle = dirFilter.trim().toLowerCase();
    if (!needle) return clean;
    return clean.filter(
      (e) =>
        (e.title || "").toLowerCase().includes(needle) ||
        e.entry_path.toLowerCase().includes(needle),
    );
  });

  const filteredSubgraph = $derived.by<GraphSubgraph | null>(() => {
    if (!subgraph) return null;
    if (graphScope === "all") return subgraph;
    const allowedIds = new Set<string>();
    for (const n of subgraph.nodes) {
      if (n.node_id === subgraph.center_id) {
        allowedIds.add(n.node_id);
      } else if (graphScope === "notes") {
        if (n.kind === "personal_note" || n.kind === "concept" || n.package_id === "ark:pkg:user.vault") {
          allowedIds.add(n.node_id);
        }
      } else if (n.kind !== "personal_note" && n.package_id !== "ark:pkg:user.vault") {
        allowedIds.add(n.node_id);
      }
    }
    return {
      ...subgraph,
      nodes: subgraph.nodes.filter((n) => allowedIds.has(n.node_id)),
      edges: subgraph.edges.filter((e) => allowedIds.has(e.from_id) && allowedIds.has(e.to_id)),
    };
  });

  function iconForFormat(fmt: string): string {
    if (fmt === "zim") return "src-wiki";
    if (fmt === "pdf") return "src-pdf";
    if (fmt === "epub") return "src-book";
    if (fmt === "pmtiles") return "map-layers";
    return "src-note";
  }

  function fmtBytes(b: number): string {
    if (b >= 1024 ** 3) return `${(b / 1024 ** 3).toFixed(2)} GiB`;
    if (b >= 1024 ** 2) return `${(b / 1024 ** 2).toFixed(1)} MiB`;
    return `${Math.max(1, Math.round(b / 1024))} KiB`;
  }

  function computePackageFilter(): string[] | null {
    if (!searchAllSources && selectedPkgId) return [selectedPkgId];
    if (sourceScope === "notes") return ["ark:pkg:user.vault"];
    if (sourceScope === "archives") {
      const ids = packages.filter((p) => p.id !== "ark:pkg:user.vault").map((p) => p.id);
      return ids.length > 0 ? ids : null;
    }
    return null;
  }

  async function runSearch(immediate = false) {
    if (searchTimer) {
      clearTimeout(searchTimer);
      searchTimer = null;
    }
    const q = query.trim();
    if (!q) {
      searchSeq += 1;
      results = [];
      return;
    }
    const exec = async () => {
      const seq = ++searchSeq;
      try {
        const res = await invoke<FusedSearchResult[]>("search_knowledge", {
          text: q,
          mode: searchMode,
          packageFilter: computePackageFilter(),
          limit: 40,
        });
        if (seq === searchSeq) results = res;
      } catch (err) {
        if (seq === searchSeq) busyMsg = String(err);
      }
    };
    if (immediate) {
      await exec();
    } else {
      searchTimer = setTimeout(() => void exec(), 120);
    }
  }

  async function loadEntries(pkgId: string, reset = true) {
    const nextOffset = reset ? 0 : entryOffset;
    try {
      const batch = await invoke<EntrySummary[]>("list_package_entries", {
        packageId: pkgId,
        offset: nextOffset,
        limit: PAGE_SIZE,
      });
      entries = reset ? batch : [...entries, ...batch];
      entryOffset = nextOffset + batch.length;
      hasMoreEntries = batch.length === PAGE_SIZE;
    } catch {
      if (reset) entries = [];
      hasMoreEntries = false;
    }
  }

  async function selectSource(pkgId: string) {
    selectedPkgId = selectedPkgId === pkgId ? "" : pkgId;
    dirFilter = "";
    if (!selectedPkgId) {
      entries = [];
      hasMoreEntries = false;
    } else {
      await loadEntries(selectedPkgId, true);
    }
    if (query.trim()) void runSearch();
  }

  function deriveShortMountId(rawPath: string): string {
    const base = rawPath
      .split(/[\\/]/)
      .filter(Boolean)
      .pop()
      ?.replace(/\.(zim|epub|pdf|md)$/i, "")
      .toLowerCase()
      .replace(/[^a-z0-9._-]+/g, ".")
      .replace(/^\.+|\.+$/g, "");
    return base ? `local.${base.slice(0, 28)}` : "local.archive";
  }

  async function browseLocalArchiveFile() {
    const picked = await pickOpenFile(
      "Select Local Offline Book or Wiki (.zim, .epub, .pdf, .md)",
      "Offline Knowledge Files",
      ["zim", "epub", "pdf", "md"],
    );
    if (picked) {
      mountPath = picked;
      mountId = deriveShortMountId(picked);
    }
  }

  async function browseLocalMarkdownFolder() {
    const picked = await pickDirectory("Select Local Markdown Documentation Folder");
    if (picked) {
      mountPath = picked;
      mountId = deriveShortMountId(picked);
    }
  }

  async function refreshSavedAnnotations() {
    try {
      savedAnnotations = await invoke<AnnotationRecord[]>("list_all_annotations_cmd", {
        kind: null,
        limit: 200,
      });
    } catch {
      savedAnnotations = [];
    }
  }

  async function deleteSavedAnnotation(annotationId: number) {
    try {
      await invoke("delete_document_annotation", { annotationId });
      await refreshSavedAnnotations();
    } catch (err) {
      busyMsg = String(err);
    }
  }

  async function openRandomArticle() {
    try {
      const hit = await invoke<RandomArticleHit>("pick_random_article_cmd", {
        packageId: !searchAllSources && selectedPkgId ? selectedPkgId : null,
      });
      workspaceStore.openDocument(hit.package_id, hit.entry_path, hit.title, "current");
    } catch (err) {
      busyMsg = String(err);
    }
  }

  async function mountLocalArchive() {
    if (!mountId.trim() || !mountPath.trim()) return;
    busyMsg = "Mounting & indexing archive zero-copy…";
    try {
      const id = mountId.trim();
      await invoke("mount_local_package", { packageId: id, path: mountPath.trim() });
      await invoke("index_mounted_package", { packageId: id, batchSize: 300 });
      await onRefreshEngine();
      showMountBar = false;
      mountPath = "";
      busyMsg = null;
      const fullId = id.startsWith("ark:pkg:") ? id : `ark:pkg:${id}`;
      selectedPkgId = fullId;
      await loadEntries(fullId, true);
    } catch (err) {
      busyMsg = String(err);
    }
  }

  async function loadGraph(overrideQuery?: string) {
    const q = (overrideQuery !== undefined ? overrideQuery : centerQuery).trim();
    graphStatus = null;
    showGraphSuggest = false;
    try {
      const res = await invoke<GraphSubgraph>("explore_knowledge_graph", {
        centerQuery: q,
        maxDepth: q ? 2 : 3,
        maxNodes: graphMaxNodes,
        includeCandidates,
      });
      subgraph = res;
      if (res.nodes.length === 0 && q) {
        graphStatus = `No graph concepts matched "${q}". Clear the filter to view the Full Graph.`;
      }
    } catch (err) {
      graphStatus = String(err);
    }
  }

  async function fetchGraphSuggestions() {
    try {
      graphSuggestions = await invoke<GraphNode[]>("suggest_graph_nodes", {
        query: centerQuery.trim(),
        limit: 8,
      });
      activeSuggestIdx = 0;
      showGraphSuggest = graphSuggestions.length > 0;
    } catch {
      graphSuggestions = [];
    }
  }

  function pickSuggestion(node: GraphNode) {
    centerQuery = node.label;
    showGraphSuggest = false;
    void loadGraph(node.label);
  }

  function handleGraphKeydown(e: KeyboardEvent) {
    if (showGraphSuggest && graphSuggestions.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        activeSuggestIdx = (activeSuggestIdx + 1) % graphSuggestions.length;
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        activeSuggestIdx = (activeSuggestIdx - 1 + graphSuggestions.length) % graphSuggestions.length;
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        pickSuggestion(graphSuggestions[activeSuggestIdx]);
        return;
      }
      if (e.key === "Escape") {
        showGraphSuggest = false;
        return;
      }
    }
    if (e.key === "Enter") {
      e.preventDefault();
      void loadGraph();
    }
  }

  async function explainConnection() {
    if (!fromConcept.trim() || !toConcept.trim()) return;
    graphStatus = null;
    try {
      pathSteps = await invoke<PathStep[]>("explain_knowledge_path", {
        fromQuery: fromConcept.trim(),
        toQuery: toConcept.trim(),
        maxHops: 5,
      });
      if (pathSteps.length === 0) {
        graphStatus = "No direct or multi-hop graph path found between those concepts.";
      }
    } catch (err) {
      graphStatus = String(err);
    }
  }

  async function reviewEdge(edgeId: number, accept: boolean) {
    try {
      await invoke("review_candidate_edge", { edgeId, accept });
      await loadGraph();
      await onRefreshEngine();
    } catch (err) {
      graphStatus = String(err);
    }
  }

  function selectGraphNode(node: GraphNode) {
    const isAlreadyFocused =
      centerQuery.trim().length > 0 && node.node_id === subgraph?.center_id;
    if (isAlreadyFocused && node.package_id && node.entry_path) {
      workspaceStore.openDocument(
        node.package_id,
        node.entry_path,
        node.label,
        themeStore.isMobile ? "current" : "split",
      );
      return;
    }
    centerQuery = node.label;
    void loadGraph(node.label);
  }

  function openGraphNodeDocument(node: GraphNode) {
    if (node.package_id && node.entry_path) {
      workspaceStore.openDocument(
        node.package_id,
        node.entry_path,
        node.label,
        themeStore.isMobile ? "current" : "split",
      );
    } else {
      centerQuery = node.label;
      void loadGraph(node.label);
    }
  }

  function updateGraphMaxNodes(nextMax: number) {
    graphMaxNodes = nextMax;
    try {
      localStorage.setItem("ark.graph.maxNodes", String(nextMax));
    } catch {}
    void loadGraph();
  }

  $effect(() => {
    if (initialSubTab && initialSubTab !== lastAppliedInitialSubTab) {
      lastAppliedInitialSubTab = initialSubTab;
      subTab = initialSubTab;
    }
    if (initialQuery !== lastAppliedInitialQuery) {
      lastAppliedInitialQuery = initialQuery;
      if (initialQuery) {
        centerQuery = initialQuery;
        if (subTab === "graph") {
          void loadGraph(initialQuery);
        }
      }
    }
  });

  $effect(() => {
    if (subTab === "graph") {
      if (!subgraph) {
        void loadGraph(centerQuery);
      }
    } else if (subTab === "saved") {
      void refreshSavedAnnotations();
    } else if (!selectedPkgId && packages.length > 0 && !query.trim()) {
      const firstId = packages[0].id;
      selectedPkgId = firstId;
      void loadEntries(firstId, true);
    }
  });
</script>

<div class="lib-shell">
  <div class="lib-modebar">
    <div class="mode-tabs">
      <button
        type="button"
        class={["m-tab", subTab === "documents" && "active"]}
        onclick={() => (subTab = "documents")}
      >
        <ArkIcon name="nav-library" size={14} {motionTier} />
        {themeStore.isMobile ? "Search" : "Documents & Search"}
      </button>
      <button
        type="button"
        class={["m-tab", subTab === "saved" && "active"]}
        onclick={() => {
          subTab = "saved";
          void refreshSavedAnnotations();
        }}
      >
        <ArkIcon name="act-bookmark" size={14} {motionTier} />
        {themeStore.isMobile ? "Saved" : "Bookmarks & Highlights"}
      </button>
      <button
        type="button"
        class={["m-tab", subTab === "graph" && "active"]}
        onclick={() => (subTab = "graph")}
      >
        <ArkIcon name="nav-atlas" size={14} {motionTier} />
        {themeStore.isMobile ? "Graph" : "Knowledge Graph"}
      </button>
    </div>
    {#if !themeStore.isMobile}
      <span class="mode-hint">
        {subTab === "documents"
          ? "Search titles, headings & full text inside all mounted archives"
          : subTab === "saved"
            ? "Every article bookmark and highlighted passage saved across your libraries"
            : "Interactive spring-physics map of connected notes & articles"}
      </span>
    {/if}
  </div>

  {#if subTab === "documents"}
    <div class={["lib-layout", themeStore.isMobile && "is-mobile"]} style="--sidebar-w: {sidebarWidth}px;">
      {#if themeStore.isMobile && mobileSourcesOpen}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <!-- svelte-ignore a11y_no_static_element_interactions -->
        <div class="drawer-backdrop" onclick={() => (mobileSourcesOpen = false)}></div>
      {/if}

      <aside class={["pkg-col", themeStore.isMobile && "mobile-drawer", mobileSourcesOpen && "open"]}>
        <div class="col-head">
          <div>
            <strong>Sources ({packages.length})</strong>
            <div class="col-sub">Notes, books &amp; wikis</div>
          </div>
          <div style="display:flex;gap:4px;align-items:center">
            <button
              type="button"
              class="ark-btn"
              style="padding:4px 8px;font-size:11.5px"
              onclick={() => (showMountBar = !showMountBar)}
            >
              <ArkIcon name="ui-plus" size={13} {motionTier} />
              Add File
            </button>
            {#if themeStore.isMobile}
              <button
                type="button"
                class="ark-btn"
                style="padding:4px 6px"
                aria-label="Close sources drawer"
                onclick={() => (mobileSourcesOpen = false)}
              >
                <ArkIcon name="ui-close" size={13} motionTier="off" />
              </button>
            {/if}
          </div>
        </div>

        <div class="scope-pills">
          {#each [
            { id: "all", label: "All" },
            { id: "notes", label: "Notes" },
            { id: "archives", label: "Archives" },
          ] as sc}
            <button
              type="button"
              class={["scope-btn", sourceScope === sc.id && "active"]}
              onclick={() => {
                sourceScope = sc.id as typeof sourceScope;
                if (query.trim()) void runSearch();
              }}
            >
              {sc.label}
            </button>
          {/each}
        </div>

        {#if showMountBar}
          <div class="mount-box">
            <div style="display:flex;gap:5px">
              <button type="button" class="ark-btn" style="flex:1;justify-content:center;font-size:11.5px" onclick={browseLocalArchiveFile}>
                File…
              </button>
              <button type="button" class="ark-btn" style="flex:1;justify-content:center;font-size:11.5px" onclick={browseLocalMarkdownFolder}>
                Folder…
              </button>
            </div>
            <input bind:value={mountId} placeholder="Short ID (e.g. physics.book)" />
            <input bind:value={mountPath} placeholder="Path to .zim / .epub / .pdf / folder" />
            <button type="button" class="ark-btn-primary" onclick={mountLocalArchive}>
              Mount &amp; Index
            </button>
          </div>
        {/if}

        <div class="pkg-list">
          {#each visiblePackages as pkg}
            <button
              type="button"
              class={["pkg-item", selectedPkgId === pkg.id && "active"]}
              data-ark-ctx-kind="source"
              data-ark-pkg={pkg.id}
              data-ark-title={pkg.display_name}
              onclick={() => {
                selectSource(pkg.id);
                mobileSourcesOpen = false;
              }}
            >
              <ArkIcon name={iconForFormat(pkg.format)} size={17} {motionTier} />
              <div class="pkg-meta">
                <strong>{pkg.display_name}</strong>
                <span>{pkg.format.toUpperCase()} · {fmtBytes(pkg.archive_bytes)}</span>
              </div>
            </button>
          {:else}
            <p class="muted">No sources match this filter.</p>
          {/each}
        </div>

        <button
          type="button"
          class="catalog-cta"
          onclick={() => workspaceStore.openView("packages")}
        >
          <ArkIcon name="act-download" size={14} {motionTier} />
          Download More Wikis &amp; Maps →
        </button>
      </aside>

      {#if !themeStore.isMobile}
        <SidebarResizer
          width={sidebarWidth}
          minWidth={210}
          maxWidth={520}
          defaultWidth={270}
          storageKey="ark.sidebar.library"
          label="Resize sources sidebar"
          onResize={(w) => (sidebarWidth = w)}
        />
      {/if}

      <section class="content-col">
        <div class="search-row">
          {#if themeStore.isMobile}
            <button
              type="button"
              class="ark-btn"
              style="padding:5px 9px;font-size:12px"
              onclick={() => (mobileSourcesOpen = !mobileSourcesOpen)}
            >
              <ArkIcon name="ui-sidebar" size={14} {motionTier} />
              Sources ({packages.length})
            </button>
          {/if}
          <div class="search-box">
            <ArkIcon name="act-search" size={16} {motionTier} />
            <input
              bind:value={query}
              oninput={() => void runSearch(false)}
              onkeydown={(e) => e.key === "Enter" && void runSearch(true)}
              placeholder="Search words inside titles & full article bodies (RU / EN)…"
            />
            {#if query}
              <button
                type="button"
                class="clear-x"
                onclick={() => {
                  query = "";
                  results = [];
                }}
              >
                ✕
              </button>
            {/if}
          </div>
          <div class="scope-pills inline" role="group" aria-label="Search Scope">
            <button
              type="button"
              class={["scope-btn", searchAllSources && "active"]}
              title="Search across ALL mounted wikis, books, and personal notes"
              onclick={() => {
                searchAllSources = true;
                if (query.trim()) void runSearch(true);
              }}
            >
              All Sources
            </button>
            <button
              type="button"
              class={["scope-btn", !searchAllSources && "active"]}
              disabled={!selectedPkgId}
              title={selectedPkgId
                ? `Search only inside ${packages.find((p) => p.id === selectedPkgId)?.display_name ?? selectedPkgId}`
                : "Select a source on the left first"}
              onclick={() => {
                if (!selectedPkgId) return;
                searchAllSources = false;
                if (query.trim()) void runSearch(true);
              }}
            >
              Selected Only
            </button>
          </div>
          <select bind:value={searchMode} onchange={() => void runSearch(true)}>
            <option value="hybrid">Smart Search (Hybrid)</option>
            <option value="lexical">Exact Words (BM25)</option>
            <option value="exact">Exact Phrase</option>
          </select>
          <button
            type="button"
            class="ark-btn"
            title="Discover a random article from your library"
            onclick={() => void openRandomArticle()}
          >
            <ArkIcon name="src-wiki" size={14} {motionTier} />
            {themeStore.isMobile ? "" : "Random"}
          </button>
        </div>

        {#if busyMsg}
          <div class="notice">{busyMsg}</div>
        {/if}

        {#if query.trim()}
          <div class="list-head">
            <span>Found <b>{results.length}</b> matching document(s)</span>
            <small>Click to read · Shift+Click to split side-by-side · Ctrl+F inside article</small>
          </div>
          <div class="hit-list">
            {#each results as hit}
              <div
                class="hit-card"
                data-ark-ctx-kind="doc"
                data-ark-pkg={hit.package_id}
                data-ark-entry={hit.entry_path}
                data-ark-title={hit.title}
              >
                <div class="hit-top">
                  <button
                    type="button"
                    class="hit-title"
                    onclick={(e) =>
                      workspaceStore.openDocument(
                        hit.package_id,
                        hit.entry_path,
                        hit.title,
                        !themeStore.isMobile && e.shiftKey ? "split" : "current",
                      )}
                  >
                    <ArkIcon
                      name={hit.package_id.includes("vault") ? "src-note" : "src-wiki"}
                      size={15}
                      {motionTier}
                    />
                    {hit.title}
                  </button>
                  <div class="hit-actions">
                    {#if !themeStore.isMobile}
                      {#each hit.match_signals.slice(0, 2) as sig}
                        <span class="sig-badge ark-mono">{sig}</span>
                      {/each}
                    {/if}
                    <span class="src-badge ark-mono">
                      {hit.package_id === "ark:pkg:user.vault"
                        ? "My Note"
                        : hit.package_id.replace("ark:pkg:", "")}
                    </span>
                    {#if !themeStore.isMobile}
                      <button
                        type="button"
                        title="Open side-by-side in split tile"
                        onclick={() =>
                          workspaceStore.openDocument(
                            hit.package_id,
                            hit.entry_path,
                            hit.title,
                            "split",
                          )}
                      >
                        <ArkIcon name="ui-sidebar" size={14} {motionTier} />
                      </button>
                    {/if}
                  </div>
                </div>
                <p class="snippet">{@html hit.snippet}</p>
              </div>
            {:else}
              <div class="empty-box" style="display:grid;justify-items:center;gap:8px">
                <ArkLottie name="special-search-not-found" size={76} loop={false} {motionTier} />
                <div>
                  No matching documents found for “{query}”. Try switching to <b>Smart Search</b> or clearing the source filter.
                </div>
              </div>
            {/each}
          </div>
        {:else if selectedPkgId}
          <div class="dir-bar">
            <div class="list-head">
              <span>
                Browsing <b>{packages.find((p) => p.id === selectedPkgId)?.display_name ?? selectedPkgId}</b>
                ({filteredEntries.length} shown)
              </span>
            </div>
            <input
              bind:value={dirFilter}
              placeholder="Filter titles in this list…"
              style="width:220px;font-size:12px"
            />
          </div>

          <div class="entry-grid">
            {#each filteredEntries as ent}
              <div
                class="entry-row-wrap"
                data-ark-ctx-kind="doc"
                data-ark-pkg={selectedPkgId}
                data-ark-entry={ent.entry_path}
                data-ark-title={ent.title || ent.entry_path}
              >
                <button
                  type="button"
                  class="entry-row"
                  onclick={(e) =>
                    workspaceStore.openDocument(
                      selectedPkgId,
                      ent.entry_path,
                      ent.title,
                      !themeStore.isMobile && e.shiftKey ? "split" : "current",
                    )}
                >
                  <ArkIcon
                    name={selectedPkgId === "ark:pkg:user.vault" ? "src-note" : "src-book"}
                    size={15}
                    {motionTier}
                  />
                  <span class="entry-title">{ent.title || ent.entry_path}</span>
                  {#if !themeStore.isMobile}
                    <span class="entry-path ark-mono">{ent.entry_path}</span>
                  {/if}
                </button>
                {#if !themeStore.isMobile}
                  <button
                    type="button"
                    class="split-open-btn"
                    title="Open in side-by-side split pane"
                    onclick={() =>
                      workspaceStore.openDocument(selectedPkgId, ent.entry_path, ent.title, "split")}
                  >
                    <ArkIcon name="ui-sidebar" size={13} {motionTier} />
                  </button>
                {/if}
              </div>
            {:else}
              <div class="empty-box">No articles found in this source.</div>
            {/each}
          </div>

          {#if hasMoreEntries}
            <button
              type="button"
              class="ark-btn"
              style="justify-content:center"
              onclick={() => loadEntries(selectedPkgId, false)}
            >
              Load More Entries…
            </button>
          {/if}
        {:else}
          <div class="empty-box">
            Pick a source on the left to browse its articles, or type above to search everything at once.
          </div>
        {/if}
      </section>
    </div>
  {:else if subTab === "saved"}
    <div style="flex:1;overflow-y:auto;padding:16px 20px;display:grid;gap:10px;align-content:start">
      <div class="list-head">
        <span>Saved Bookmarks &amp; Highlights (<b>{savedAnnotations.length}</b>)</span>
        <small>Click any item to jump straight back to its source article · Shift+Click to split</small>
      </div>
      {#each savedAnnotations as ann (ann.annotation_id)}
        <div class="hit-card">
          <div class="hit-top">
            <button
              type="button"
              class="hit-title"
              onclick={(e) =>
                workspaceStore.openDocument(
                  ann.package_id,
                  ann.entry_path,
                  ann.entry_path.split("/").pop()?.replace(/\.md$/i, ""),
                  e.shiftKey ? "split" : "current",
                )}
            >
              <ArkIcon
                name={ann.kind === "bookmark" ? "act-bookmark" : "act-highlight"}
                size={15}
                {motionTier}
              />
              {ann.entry_path.split("/").pop()?.replace(/\.md$/i, "").replace(/_/g, " ") || ann.entry_path}
            </button>
            <div class="hit-actions">
              <span class="sig-badge ark-mono" style="text-transform:uppercase">{ann.kind}</span>
              <span class="src-badge ark-mono">{ann.package_id.replace("ark:pkg:", "")}</span>
              <button
                type="button"
                title="Delete saved bookmark/highlight"
                onclick={() => void deleteSavedAnnotation(ann.annotation_id)}
              >
                <ArkIcon name="ui-trash" size={13} motionTier="off" />
              </button>
            </div>
          </div>
          {#if ann.selected_quote}
            <p class="snippet">“{ann.selected_quote}”</p>
          {/if}
        </div>
      {:else}
        <div class="empty-box">
          No bookmarks or highlights yet. Click the Bookmark icon or select any passage inside the Reader to save it here!
        </div>
      {/each}
    </div>
  {:else}
    <div class="graph-tab-body">
      <div class="graph-toolbar">
        <div class="autocomplete-host">
          <div class="graph-search-box">
            <ArkIcon name="act-search" size={14} {motionTier} />
            <input
              bind:value={centerQuery}
              onfocus={fetchGraphSuggestions}
              oninput={() => {
                void fetchGraphSuggestions();
                if (!centerQuery.trim()) {
                  void loadGraph("");
                }
              }}
              onblur={() => setTimeout(() => (showGraphSuggest = false), 160)}
              onkeydown={handleGraphKeydown}
              placeholder="All installed documents & notes — type to focus a topic…"
            />
            {#if centerQuery}
              <button
                type="button"
                class="clear-x"
                title="Clear filter and show Full Graph"
                onclick={() => {
                  centerQuery = "";
                  void loadGraph("");
                }}
              >
                ✕
              </button>
            {/if}
          </div>
          {#if showGraphSuggest && graphSuggestions.length > 0}
            <div class="suggest-dropdown">
              {#each graphSuggestions as item, idx}
                <button
                  type="button"
                  class={["suggest-row", idx === activeSuggestIdx && "active"]}
                  onmousedown={(e) => {
                    e.preventDefault();
                    pickSuggestion(item);
                  }}
                >
                  <ArkIcon
                    name={item.kind === "personal_note"
                      ? "src-note"
                      : item.kind === "document"
                        ? "src-book"
                        : "node-concept"}
                    size={13}
                    {motionTier}
                  />
                  <span class="s-label">{item.label}</span>
                  <span class="s-kind ark-mono">{item.kind.replace("_", " ")}</span>
                </button>
              {/each}
            </div>
          {/if}
        </div>

        <button type="button" class="ark-btn-primary" onclick={() => loadGraph()}>
          Explore
        </button>

        <button
          type="button"
          class={[!centerQuery.trim() ? "ark-btn-primary" : "ark-btn"]}
          title="Zoom out to show the entire connected knowledge graph across all installed packages"
          onclick={() => {
            centerQuery = "";
            void loadGraph("");
          }}
        >
          Full Graph
        </button>

        <div class="scope-pills inline">
          {#each [
            { id: "all", label: "All" },
            { id: "notes", label: "My Notes" },
            { id: "archives", label: "Archives" },
          ] as sc}
            <button
              type="button"
              class={["scope-btn", graphScope === sc.id && "active"]}
              onclick={() => (graphScope = sc.id as typeof graphScope)}
            >
              {sc.label}
            </button>
          {/each}
        </div>

        <label class="cand-toggle">
          <input type="checkbox" bind:checked={includeCandidates} onchange={() => loadGraph()} />
          Auto links
        </label>
      </div>

      {#if filteredSubgraph}
        <GraphCanvas
          subgraph={filteredSubgraph}
          isGlobalOverview={!centerQuery.trim()}
          maxNodes={graphMaxNodes}
          {motionTier}
          onSelectNode={selectGraphNode}
          onOpenDocument={openGraphNodeDocument}
          onChangeMaxNodes={updateGraphMaxNodes}
          onReviewEdge={reviewEdge}
        />
      {/if}

      <details class="why-box" open={pathSteps.length > 0 || Boolean(graphStatus)}>
        <summary class="why-summary">
          <ArkIcon name="act-explain-path" size={15} {motionTier} />
          <span>Path Finder — Explain how two concepts or documents connect</span>
        </summary>
        <div class="graph-toolbar" style="margin-top:8px">
          <input bind:value={fromConcept} placeholder="From concept or document…" style="flex:1" />
          <span>→</span>
          <input bind:value={toConcept} placeholder="To concept or document…" style="flex:1" />
          <button type="button" class="ark-btn" onclick={explainConnection}>
            Why Connected?
          </button>
        </div>

        {#if pathSteps.length > 0}
          <div class="path-steps">
            {#each pathSteps as step}
              <div class="step-chip">
                <b>{step.from_label}</b> → <b>{step.to_label}</b>
                <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
                  ({step.edge.relation} · {step.edge.origin})
                </span>
                <div style="font-size:11.5px;color:var(--ark-ink-muted)">{step.edge.explanation}</div>
              </div>
            {/each}
          </div>
        {/if}

        {#if graphStatus}
          <small style="color:var(--ark-ink-muted)">{graphStatus}</small>
        {/if}
      </details>
    </div>
  {/if}
</div>

<style>
  .lib-shell {
    height: 100%;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }
  .lib-modebar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
    padding: 7px 14px;
    background: var(--ark-bg-elev);
    border-bottom: 1px solid var(--ark-line);
    flex-shrink: 0;
  }
  .mode-tabs {
    display: inline-flex;
    gap: 4px;
    padding: 2px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .m-tab {
    padding: 5px 11px;
    font-size: 12.2px;
    border-radius: 5px;
    color: var(--ark-ink-muted);
  }
  .m-tab.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .mode-hint {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
  }
  .lib-layout {
    flex: 1;
    min-height: 0;
    display: flex;
    overflow: hidden;
    position: relative;
  }
  .drawer-backdrop {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.36);
    z-index: 24;
  }
  .pkg-col.mobile-drawer {
    position: absolute;
    top: 0;
    bottom: 0;
    left: 0;
    width: min(295px, 86vw);
    max-height: none;
    z-index: 25;
    border-right: 1px solid var(--ark-line-strong);
    box-shadow: 16px 0 38px rgba(0, 0, 0, 0.28);
    transform: translateX(-104%);
    transition: transform 0.18s ease;
  }
  .pkg-col.mobile-drawer.open {
    transform: translateX(0);
  }
  .pkg-col {
    width: var(--sidebar-w, 270px);
    min-width: 0;
    flex-shrink: 0;
    background: var(--ark-bg-elev);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 9px;
    overflow-y: auto;
    overflow-x: hidden;
  }
  .col-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 6px;
  }
  .col-sub {
    font-size: 11px;
    color: var(--ark-ink-muted);
  }
  .scope-pills {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    gap: 2px;
    padding: 2px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .scope-pills.inline {
    display: inline-flex;
  }
  .scope-btn {
    justify-content: center;
    padding: 4px 8px;
    font-size: 11.5px;
    border-radius: 5px;
    color: var(--ark-ink-muted);
  }
  .scope-btn.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .mount-box {
    display: grid;
    gap: 6px;
    padding: 9px;
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-card);
  }
  .pkg-list {
    display: grid;
    gap: 5px;
    flex: 1;
    align-content: start;
  }
  .pkg-item {
    width: 100%;
    text-align: left;
    padding: 8px 10px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    border-radius: var(--ark-radius-sm);
  }
  .pkg-item.active {
    border-color: var(--ark-accent);
    background: color-mix(in srgb, var(--ark-accent) 11%, var(--ark-bg-card));
  }
  .pkg-meta {
    display: grid;
    min-width: 0;
  }
  .pkg-meta strong {
    font-size: 12.5px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .pkg-meta span {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
  }
  .catalog-cta {
    width: 100%;
    justify-content: center;
    padding: 8px 10px;
    font-size: 12px;
    font-weight: 600;
    border: 1px dashed var(--ark-line-strong);
    background: var(--ark-bg-card);
    border-radius: var(--ark-radius-sm);
    margin-top: auto;
  }
  .content-col {
    flex: 1;
    min-width: 0;
    padding: 14px 18px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 11px;
  }
  .search-row {
    display: flex;
    gap: 8px;
    flex-wrap: wrap;
  }
  .search-box {
    flex: 1;
    min-width: 240px;
    display: flex;
    align-items: center;
    gap: 8px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    padding: 0 10px;
  }
  .search-box input {
    flex: 1;
    border: 0;
    background: transparent;
  }
  .clear-x {
    font-size: 11px;
    color: var(--ark-ink-muted);
    padding: 2px 5px;
  }
  .dir-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 10px;
    flex-wrap: wrap;
  }
  .list-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 12px;
    color: var(--ark-ink-muted);
    gap: 10px;
  }
  .list-head b {
    color: var(--ark-ink);
  }
  .notice {
    padding: 8px 12px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line-strong);
    font-size: 12.5px;
  }
  .hit-list,
  .entry-grid {
    display: grid;
    gap: 6px;
  }
  .hit-card {
    padding: 11px 13px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
  }
  .hit-top {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 8px;
  }
  .hit-title {
    font-weight: 650;
    font-size: 14px;
    padding: 2px 4px;
    text-align: left;
  }
  .hit-actions {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 11px;
    color: var(--ark-ink-muted);
    flex-wrap: wrap;
  }
  .sig-badge {
    font-size: 9.8px;
    padding: 1px 6px;
    border-radius: 99px;
    background: color-mix(in srgb, var(--ark-ok) 14%, var(--ark-bg-card));
    color: var(--ark-ok);
    border: 1px solid color-mix(in srgb, var(--ark-ok) 40%, transparent);
  }
  .src-badge {
    font-size: 10.5px;
    padding: 2px 7px;
    border-radius: 99px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
  }
  .snippet {
    margin: 5px 0 0;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
  }
  .snippet :global(b) {
    color: var(--ark-ink);
    background: color-mix(in srgb, var(--ark-accent) 18%, transparent);
    padding: 0 2px;
    border-radius: 3px;
  }
  .entry-row-wrap {
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .entry-row {
    flex: 1;
    min-width: 0;
    justify-content: flex-start;
    padding: 8px 11px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    text-align: left;
  }
  .entry-title {
    flex: 1;
    font-weight: 550;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .entry-path {
    font-size: 11px;
    color: var(--ark-ink-muted);
    max-width: 240px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .split-open-btn {
    padding: 8px;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-elev);
    border-radius: var(--ark-radius-sm);
    color: var(--ark-ink-muted);
  }
  .empty-box {
    padding: 20px;
    text-align: center;
    border: 1px dashed var(--ark-line-strong);
    border-radius: var(--ark-radius);
    color: var(--ark-ink-muted);
    font-size: 12.5px;
  }
  .graph-tab-body {
    flex: 1;
    overflow-y: auto;
    padding: 14px 18px;
    display: grid;
    gap: 12px;
    align-content: start;
  }
  .graph-toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .autocomplete-host {
    position: relative;
    flex: 1;
    min-width: 210px;
  }
  .graph-search-box {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 0 9px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .graph-search-box input {
    flex: 1;
    min-width: 0;
    border: 0;
    background: transparent;
    padding: 6px 2px;
  }
  .why-summary {
    display: flex;
    align-items: center;
    gap: 8px;
    cursor: pointer;
    font-size: 12.5px;
    font-weight: 600;
    color: var(--ark-ink-muted);
    user-select: none;
  }
  .suggest-dropdown {
    position: absolute;
    left: 0;
    right: 0;
    top: calc(100% + 4px);
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    box-shadow: 0 14px 36px rgba(0, 0, 0, 0.25);
    z-index: 30;
    padding: 4px;
    display: grid;
    gap: 2px;
  }
  .suggest-row {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 9px;
    border-radius: 5px;
    text-align: left;
    font-size: 12.5px;
  }
  .suggest-row.active,
  .suggest-row:hover {
    background: color-mix(in srgb, var(--ark-accent) 13%, var(--ark-bg-elev));
  }
  .s-label {
    flex: 1;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .s-kind {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
  }
  .cand-toggle {
    font-size: 12px;
    color: var(--ark-ink-muted);
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .why-box {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 12px 14px;
    display: grid;
    gap: 8px;
  }
  .path-steps {
    display: grid;
    gap: 5px;
  }
  .step-chip {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 7px 10px;
    font-size: 12px;
  }
  .muted {
    color: var(--ark-ink-muted);
    font-size: 12.5px;
  }
  @media (max-width: 720px) {
    .lib-layout:not(.is-mobile) {
      flex-direction: column;
    }
    .lib-layout:not(.is-mobile) .pkg-col {
      width: 100%;
      max-height: 190px;
      border-bottom: 1px solid var(--ark-line);
    }
  }
</style>
