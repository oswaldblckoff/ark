<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import GraphCanvas, { type GraphNode, type GraphSubgraph } from "../GraphCanvas.svelte";
  import { workspaceStore } from "../lib/workspace.svelte";
  import type { MotionTier, PathStep } from "../lib/types";
  import ArkIcon from "../components/ArkIcon.svelte";

  interface Props {
    initialQuery?: string;
    motionTier: MotionTier;
    onRefreshEngine: () => Promise<void>;
  }

  let { initialQuery = "", motionTier, onRefreshEngine }: Props = $props();

  let centerQuery = $state("");
  let includeCandidates = $state(true);
  let subgraph = $state<GraphSubgraph | null>(null);
  let suggestions = $state<GraphNode[]>([]);
  let showSuggestions = $state(false);
  let activeSuggestIdx = $state(0);

  let fromConcept = $state("Welcome to ARK Ecosystem");
  let toConcept = $state("Hybrid Tiling & Knowledge Graph");
  let pathSteps = $state<PathStep[]>([]);

  let mapId = $state("world.basemap");
  let mapPath = $state("");
  let mountedMaps = $state<
    { map_id: string; min_zoom: number; max_zoom: number; tile_format: string }[]
  >([]);
  let lat = $state(40.4093);
  let lon = $state(49.8671);
  let radiusKm = $state(120);
  let nearby = $state<
    {
      pin: { package_id: string; entry_path: string; title: string; lat: number; lon: number };
      distance_km: number;
    }[]
  >([]);
  let statusMsg = $state<string | null>(null);

  async function loadGraph(overrideQuery?: string) {
    const q = (overrideQuery ?? centerQuery).trim();
    statusMsg = null;
    showSuggestions = false;
    try {
      const res = await invoke<GraphSubgraph>("explore_knowledge_graph", {
        centerQuery: q,
        maxDepth: 2,
        maxNodes: 42,
        includeCandidates,
      });
      subgraph = res;
      const centerNode = res.nodes.find((n) => n.node_id === res.center_id);
      if (centerNode && !q) {
        centerQuery = centerNode.label;
      }
      if (res.nodes.length === 0 && q) {
        statusMsg = `No graph concepts matched "${q}". Try typing a shorter prefix.`;
      }
    } catch (err) {
      statusMsg = String(err);
    }
  }

  async function fetchSuggestions() {
    try {
      suggestions = await invoke<GraphNode[]>("suggest_graph_nodes", {
        query: centerQuery.trim(),
        limit: 8,
      });
      activeSuggestIdx = 0;
      showSuggestions = suggestions.length > 0;
    } catch {
      suggestions = [];
    }
  }

  function pickSuggestion(node: GraphNode) {
    centerQuery = node.label;
    showSuggestions = false;
    void loadGraph(node.label);
  }

  function handleQueryKeydown(e: KeyboardEvent) {
    if (showSuggestions && suggestions.length > 0) {
      if (e.key === "ArrowDown") {
        e.preventDefault();
        activeSuggestIdx = (activeSuggestIdx + 1) % suggestions.length;
        return;
      }
      if (e.key === "ArrowUp") {
        e.preventDefault();
        activeSuggestIdx = (activeSuggestIdx - 1 + suggestions.length) % suggestions.length;
        return;
      }
      if (e.key === "Tab") {
        e.preventDefault();
        pickSuggestion(suggestions[activeSuggestIdx]);
        return;
      }
      if (e.key === "Escape") {
        showSuggestions = false;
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
    statusMsg = null;
    try {
      pathSteps = await invoke<PathStep[]>("explain_knowledge_path", {
        fromQuery: fromConcept.trim(),
        toQuery: toConcept.trim(),
        maxHops: 5,
      });
      if (pathSteps.length === 0) {
        statusMsg = "No direct or multi-hop graph path found between those two concepts.";
      }
    } catch (err) {
      statusMsg = String(err);
    }
  }

  async function reviewEdge(edgeId: number, accept: boolean) {
    try {
      await invoke("review_candidate_edge", { edgeId, accept });
      await loadGraph();
      await onRefreshEngine();
    } catch (err) {
      statusMsg = String(err);
    }
  }

  function selectNode(node: GraphNode) {
    if (node.node_id === subgraph?.center_id && node.package_id && node.entry_path) {
      workspaceStore.openDocument(node.package_id, node.entry_path, node.label, "split");
      return;
    }
    if (node.package_id && node.entry_path && node.node_id !== subgraph?.center_id) {
      centerQuery = node.label;
      void loadGraph(node.label);
      return;
    }
    centerQuery = node.label;
    void loadGraph(node.label);
  }

  async function searchGeoNearby() {
    try {
      nearby = await invoke("query_map_nearby", {
        lat: Number(lat),
        lon: Number(lon),
        radiusKm: Number(radiusKm),
        limit: 20,
      });
      mountedMaps = await invoke("list_mounted_maps");
    } catch (err) {
      statusMsg = String(err);
    }
  }

  async function mountPmtiles() {
    if (!mapId.trim() || !mapPath.trim()) return;
    try {
      await invoke("mount_pmtiles_map", { mapId: mapId.trim(), path: mapPath.trim() });
      mapPath = "";
      mountedMaps = await invoke("list_mounted_maps");
      await onRefreshEngine();
      statusMsg = "Mounted zero-copy PMTiles v3 basemap.";
    } catch (err) {
      statusMsg = String(err);
    }
  }

  $effect(() => {
    if (initialQuery) {
      centerQuery = initialQuery;
    }
    void loadGraph(initialQuery || "");
    void searchGeoNearby();
  });
</script>

<div class="atlas-page">
  <section class="panel">
    <div class="panel-head">
      <div class="title-group">
        <ArkIcon name="nav-atlas" size={18} {motionTier} />
        <strong>Hybrid Knowledge Graph</strong>
      </div>
      <label class="cand-toggle">
        <input type="checkbox" bind:checked={includeCandidates} onchange={() => loadGraph()} />
        Auto-discovered candidate links
      </label>
    </div>

    <div class="bar-row search-wrap">
      <div class="autocomplete-host">
        <input
          bind:value={centerQuery}
          onfocus={fetchSuggestions}
          oninput={fetchSuggestions}
          onblur={() => setTimeout(() => (showSuggestions = false), 160)}
          onkeydown={handleQueryKeydown}
          placeholder="Search any concept prefix or substring (e.g. MA, MAİ, Tiling, ARK)…"
          style="width:100%"
        />

        {#if showSuggestions && suggestions.length > 0}
          <div class="suggest-dropdown">
            {#each suggestions as item, idx}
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
        <ArkIcon name="act-search" size={14} {motionTier} />
        Explore
      </button>

      {#if subgraph}
        {#each [subgraph.nodes.find((n) => n.node_id === subgraph!.center_id)] as centerNode}
          {#if centerNode && centerNode.package_id && centerNode.entry_path}
            <button
              type="button"
              class="ark-btn"
              title="Open Center Document in Split Reader"
              onclick={() =>
                workspaceStore.openDocument(
                  centerNode.package_id!,
                  centerNode.entry_path!,
                  centerNode.label,
                  "split",
                )}
            >
              <ArkIcon name="src-book" size={14} {motionTier} />
              Open Article
            </button>
          {/if}
        {/each}
      {/if}
    </div>

    {#if subgraph}
      <GraphCanvas {subgraph} onSelectNode={selectNode} onReviewEdge={reviewEdge} />
    {/if}

    <div class="why-box">
      <div class="bar-row">
        <ArkIcon name="act-explain-path" size={16} {motionTier} />
        <input
          bind:value={fromConcept}
          onkeydown={(e) => e.key === "Enter" && explainConnection()}
          placeholder="From concept (prefix ok)…"
          style="flex:1"
        />
        <span>→</span>
        <input
          bind:value={toConcept}
          onkeydown={(e) => e.key === "Enter" && explainConnection()}
          placeholder="To concept (prefix ok)…"
          style="flex:1"
        />
        <button type="button" class="ark-btn" onclick={explainConnection}>
          Why Connected?
        </button>
      </div>
      {#if pathSteps.length > 0}
        <div class="path-steps">
          {#each pathSteps as step}
            <div class="step-chip">
              <div>
                <b>{step.from_label}</b> → <b>{step.to_label}</b>
                <span class="ark-mono" style="font-size:11.5px;color:var(--ark-ink-muted)">
                  ({step.edge.relation} · {step.edge.origin}
                  {#if step.edge.confidence !== null}
                    · {(step.edge.confidence * 100).toFixed(0)}%
                  {/if})
                </span>
              </div>
              <div style="font-size:11.5px;color:var(--ark-ink-muted);margin-top:2px">
                {step.edge.explanation}
              </div>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </section>

  <section class="panel">
    <div class="panel-head">
      <div class="title-group">
        <ArkIcon name="map-layers" size={18} {motionTier} />
        <strong>Offline Vector Maps (PMTiles v3) &amp; Spatial Knowledge Pins</strong>
      </div>
      <span class="ark-mono" style="font-size:11.5px;color:var(--ark-ink-muted)">
        {mountedMaps.length} mounted .pmtiles
      </span>
    </div>

    <div class="bar-row">
      <input bind:value={mapId} placeholder="Map ID (e.g. caucasus.osm)" style="width:160px" />
      <input bind:value={mapPath} placeholder="Local path to .pmtiles archive…" style="flex:1" />
      <button type="button" class="ark-btn" onclick={mountPmtiles}>
        <ArkIcon name="act-import" size={14} {motionTier} />
        Mount PMTiles
      </button>
    </div>

    <div class="bar-row">
      <ArkIcon name="map-locate" size={16} {motionTier} />
      <input type="number" step="0.01" bind:value={lat} placeholder="Lat" style="width:110px" />
      <input type="number" step="0.01" bind:value={lon} placeholder="Lon" style="width:110px" />
      <input
        type="number"
        step="10"
        bind:value={radiusKm}
        placeholder="Radius km"
        style="width:105px"
      />
      <button type="button" class="ark-btn-primary" onclick={searchGeoNearby}>
        <ArkIcon name="map-pin" size={14} {motionTier} />
        Find Nearby Articles
      </button>
    </div>

    {#if nearby.length > 0}
      <div class="geo-list">
        {#each nearby as hit}
          <button
            type="button"
            class="geo-item"
            onclick={(e) =>
              workspaceStore.openDocument(
                hit.pin.package_id,
                hit.pin.entry_path,
                hit.pin.title,
                e.shiftKey ? "split" : "current",
              )}
          >
            <ArkIcon name="node-place" size={16} {motionTier} />
            <span style="flex:1;font-weight:600">{hit.pin.title}</span>
            <span class="ark-mono" style="font-size:11.5px;color:var(--ark-ink-muted)">
              {hit.distance_km.toFixed(1)} km · {hit.pin.lat.toFixed(3)}, {hit.pin.lon.toFixed(3)}
            </span>
          </button>
        {/each}
      </div>
    {/if}

    {#if statusMsg}
      <small style="color:var(--ark-ink-muted)">{statusMsg}</small>
    {/if}
  </section>
</div>

<style>
  .atlas-page {
    height: 100%;
    overflow-y: auto;
    padding: 16px 20px;
    display: grid;
    gap: 14px;
    align-content: start;
  }
  .panel {
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    padding: 14px 16px;
    display: grid;
    gap: 11px;
  }
  .panel-head,
  .title-group,
  .bar-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .panel-head {
    justify-content: space-between;
  }
  .cand-toggle {
    font-size: 12px;
    color: var(--ark-ink-muted);
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .autocomplete-host {
    position: relative;
    flex: 1;
    min-width: 220px;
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
  .why-box {
    border-top: 1px solid var(--ark-line);
    padding-top: 10px;
    display: grid;
    gap: 8px;
  }
  .path-steps,
  .geo-list {
    display: grid;
    gap: 6px;
  }
  .step-chip,
  .geo-item {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 8px 11px;
    text-align: left;
  }
  .geo-item {
    width: 100%;
  }
</style>
