<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import GraphCanvas, { type GraphNode, type GraphSubgraph } from "../GraphCanvas.svelte";
  import { themeStore } from "../lib/theme.svelte";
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
  let scopeFilter = $state<"all" | "notes" | "archives">("all");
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
  let downloadingStarterMap = $state(false);
  let lat = $state(40.4093);
  let lon = $state(49.8671);
  let radiusKm = $state(120);
  let nearby = $state<
    {
      pin: { package_id: string; entry_path: string; title: string; lat: number; lon: number };
      distance_km: number;
    }[]
  >([]);
  let mapCanvasEl = $state<HTMLCanvasElement | null>(null);
  let statusMsg = $state<string | null>(null);

  // Filtered subgraph keeps personal notes clean even when gigabytes of encyclopaedias are mounted!
  const filteredSubgraph = $derived.by<GraphSubgraph | null>(() => {
    if (!subgraph) return null;
    if (scopeFilter === "all") return subgraph;
    const allowedIds = new Set<string>();
    for (const n of subgraph.nodes) {
      if (n.node_id === subgraph.center_id) {
        allowedIds.add(n.node_id);
      } else if (scopeFilter === "notes") {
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

  async function loadGraph(overrideQuery?: string) {
    const q = (overrideQuery ?? centerQuery).trim();
    statusMsg = null;
    showSuggestions = false;
    try {
      const res = await invoke<GraphSubgraph>("explore_knowledge_graph", {
        centerQuery: q,
        maxDepth: 2,
        maxNodes: 48,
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
    centerQuery = node.label;
    void loadGraph(node.label);
  }

  async function searchGeoNearby() {
    try {
      nearby = await invoke("query_map_nearby", {
        lat: Number(lat),
        lon: Number(lon),
        radiusKm: Number(radiusKm),
        limit: 24,
      });
      mountedMaps = await invoke("list_mounted_maps");
    } catch (err) {
      statusMsg = String(err);
    }
  }

  async function downloadStarterMap() {
    downloadingStarterMap = true;
    statusMsg = "Downloading Protomaps Florence Vector Map (6.3 MB) with SHA-256 verification…";
    try {
      await invoke("install_overlay_package", {
        packageId: "ark:pkg:maps.protomaps.firenze",
      });
      await onRefreshEngine();
      await searchGeoNearby();
      lat = 43.7696;
      lon = 11.2558;
      statusMsg = "Florence offline vector map (.pmtiles v3) downloaded and mounted!";
    } catch (err) {
      statusMsg = `Map download failed: ${String(err)}`;
    } finally {
      downloadingStarterMap = false;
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

  // Draw crisp HiDPI coordinate grid & spatial pins plot
  $effect(() => {
    if (!mapCanvasEl) return;
    const pal = themeStore.activePalette;
    const dpr = Math.max(1, window.devicePixelRatio || 1);
    const cssW = Math.max(320, mapCanvasEl.clientWidth || 640);
    const cssH = 210;
    mapCanvasEl.width = Math.round(cssW * dpr);
    mapCanvasEl.height = Math.round(cssH * dpr);
    const ctx = mapCanvasEl.getContext("2d");
    if (!ctx) return;

    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, cssW, cssH);

    // Subtle equirectangular graticule
    ctx.strokeStyle = pal.line;
    ctx.lineWidth = 1;
    for (let x = 0; x <= cssW; x += 48) {
      ctx.beginPath();
      ctx.moveTo(x, 0);
      ctx.lineTo(x, cssH);
      ctx.stroke();
    }
    for (let y = 0; y <= cssH; y += 35) {
      ctx.beginPath();
      ctx.moveTo(0, y);
      ctx.lineTo(cssW, y);
      ctx.stroke();
    }

    // Center crosshair
    const cx = cssW / 2;
    const cy = cssH / 2;
    ctx.strokeStyle = pal.lineStrong;
    ctx.setLineDash([4, 4]);
    ctx.beginPath();
    ctx.arc(cx, cy, Math.min(cssW, cssH) * 0.38, 0, Math.PI * 2);
    ctx.stroke();
    ctx.setLineDash([]);

    ctx.fillStyle = pal.accent;
    ctx.beginPath();
    ctx.arc(cx, cy, 5, 0, Math.PI * 2);
    ctx.fill();

    ctx.fillStyle = pal.inkMuted;
    ctx.font = '10.5px ui-monospace, Consolas, monospace';
    ctx.fillText(`Center ${Number(lat).toFixed(3)}, ${Number(lon).toFixed(3)} · ${radiusKm} km`, 10, cssH - 10);

    // Plot nearby pins relative to center
    const maxDeg = Math.max(0.05, Number(radiusKm) / 111.0);
    for (const hit of nearby) {
      const dx = (hit.pin.lon - Number(lon)) / maxDeg;
      const dy = -(hit.pin.lat - Number(lat)) / maxDeg;
      const px = cx + dx * (Math.min(cssW, cssH) * 0.38);
      const py = cy + dy * (Math.min(cssW, cssH) * 0.38);

      ctx.fillStyle = pal.ok;
      ctx.beginPath();
      ctx.arc(px, py, 6, 0, Math.PI * 2);
      ctx.fill();
      ctx.strokeStyle = pal.bgCard;
      ctx.lineWidth = 1.5;
      ctx.stroke();

      ctx.fillStyle = pal.ink;
      ctx.font = '600 11px system-ui, sans-serif';
      ctx.fillText(hit.pin.title.slice(0, 26), px + 9, py + 4);
    }
  });

  $effect(() => {
    if (initialQuery) centerQuery = initialQuery;
    void loadGraph(initialQuery || "");
    void searchGeoNearby();
  });
</script>

<div class="atlas-page">
  <section class="panel">
    <div class="panel-head">
      <div class="title-group">
        <ArkIcon name="nav-atlas" size={18} {motionTier} />
        <div>
          <strong>Living Knowledge Graph</strong>
          <div class="sub-hint">
            See how your personal notes and offline archives link together — grab any node to pull connected ideas.
          </div>
        </div>
      </div>

      <div class="head-controls">
        <div class="scope-pills">
          {#each [
            { id: "all", label: "All" },
            { id: "notes", label: "My Notes" },
            { id: "archives", label: "Archives" },
          ] as sc}
            <button
              type="button"
              class={["scope-btn", scopeFilter === sc.id && "active"]}
              onclick={() => (scopeFilter = sc.id as typeof scopeFilter)}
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
    </div>

    <div class="bar-row search-wrap">
      <div class="autocomplete-host">
        <input
          bind:value={centerQuery}
          onfocus={fetchSuggestions}
          oninput={fetchSuggestions}
          onblur={() => setTimeout(() => (showSuggestions = false), 160)}
          onkeydown={handleQueryKeydown}
          placeholder="Search any concept or note (supports prefixes & Unicode, e.g. MA → MAİN)…"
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
              title="Open Center Article in Split Reader"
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

    {#if filteredSubgraph}
      <GraphCanvas
        subgraph={filteredSubgraph}
        {motionTier}
        onSelectNode={selectNode}
        onReviewEdge={reviewEdge}
      />
    {/if}

    <div class="why-box">
      <div class="bar-row">
        <ArkIcon name="act-explain-path" size={16} {motionTier} />
        <input
          bind:value={fromConcept}
          onkeydown={(e) => e.key === "Enter" && explainConnection()}
          placeholder="From concept…"
          style="flex:1"
        />
        <span>→</span>
        <input
          bind:value={toConcept}
          onkeydown={(e) => e.key === "Enter" && explainConnection()}
          placeholder="To concept…"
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
        <div>
          <strong>Offline Maps (PMTiles v3) &amp; Spatial Pins</strong>
          <div class="sub-hint">
            Zero-copy vector maps read directly from disk. Tag any note with <code>geo:lat,lon</code> to pin it here.
          </div>
        </div>
      </div>
      <span class="ark-mono status-chip">
        {mountedMaps.length} map(s) mounted
      </span>
    </div>

    {#if mountedMaps.length === 0}
      <div class="map-empty-cta">
        <div>
          <strong>No offline map archive downloaded yet</strong>
          <p>
            Grab the verified <b>Florence Vector Map (6.3 MB, OpenStreetMap / Protomaps)</b> in one click or mount any local <code>.pmtiles</code> file from your computer.
          </p>
        </div>
        <button
          type="button"
          class="ark-btn-primary"
          disabled={downloadingStarterMap}
          onclick={downloadStarterMap}
        >
          <ArkIcon name="act-download" size={14} {motionTier} />
          {downloadingStarterMap ? "Downloading Map…" : "Download Starter Map (6.3 MB)"}
        </button>
      </div>
    {:else}
      <div class="mounted-map-list">
        {#each mountedMaps as m}
          <div class="map-badge">
            <ArkIcon name="map-layers" size={14} {motionTier} />
            <strong>{m.map_id}</strong>
            <span class="ark-mono">z{m.min_zoom}–z{m.max_zoom} · {m.tile_format}</span>
          </div>
        {/each}
      </div>
    {/if}

    <div class="radar-wrap">
      <canvas bind:this={mapCanvasEl} class="radar-canvas"></canvas>
    </div>

    <div class="bar-row">
      <ArkIcon name="map-locate" size={16} {motionTier} />
      <input type="number" step="0.01" bind:value={lat} placeholder="Lat" style="width:105px" />
      <input type="number" step="0.01" bind:value={lon} placeholder="Lon" style="width:105px" />
      <input
        type="number"
        step="10"
        bind:value={radiusKm}
        placeholder="Radius km"
        style="width:100px"
      />
      <button type="button" class="ark-btn-primary" onclick={searchGeoNearby}>
        <ArkIcon name="map-pin" size={14} {motionTier} />
        Scan Nearby Pins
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

    <details class="mount-local-details">
      <summary>Mount a custom local .pmtiles file from disk</summary>
      <div class="bar-row" style="margin-top:8px">
        <input bind:value={mapId} placeholder="Map ID (e.g. caucasus.osm)" style="width:170px" />
        <input bind:value={mapPath} placeholder="Full path to local .pmtiles archive…" style="flex:1" />
        <button type="button" class="ark-btn" onclick={mountPmtiles}>
          <ArkIcon name="act-import" size={14} {motionTier} />
          Mount File
        </button>
      </div>
    </details>

    {#if statusMsg}
      <div class="status-note">{statusMsg}</div>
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
  .head-controls,
  .bar-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .panel-head {
    justify-content: space-between;
  }
  .sub-hint {
    font-size: 11.5px;
    color: var(--ark-ink-muted);
    margin-top: 1px;
  }
  .scope-pills {
    display: inline-flex;
    padding: 2px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    gap: 2px;
  }
  .scope-btn {
    padding: 3px 9px;
    font-size: 11.5px;
    border-radius: 5px;
    color: var(--ark-ink-muted);
  }
  .scope-btn.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .cand-toggle {
    font-size: 12px;
    color: var(--ark-ink-muted);
    display: flex;
    align-items: center;
    gap: 5px;
  }
  .status-chip {
    font-size: 11px;
    padding: 3px 9px;
    border-radius: 99px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    color: var(--ark-ink-muted);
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
  .map-empty-cta {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 14px;
    flex-wrap: wrap;
    padding: 12px 14px;
    background: var(--ark-bg-card);
    border: 1.5px dashed var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
  }
  .map-empty-cta p {
    margin: 3px 0 0;
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .mounted-map-list {
    display: flex;
    flex-wrap: wrap;
    gap: 7px;
  }
  .map-badge {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    padding: 5px 10px;
    border-radius: var(--ark-radius-sm);
    background: color-mix(in srgb, var(--ark-ok) 12%, var(--ark-bg-card));
    border: 1px solid var(--ark-ok);
    font-size: 12px;
  }
  .map-badge span {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
  }
  .radar-wrap {
    width: 100%;
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    overflow: hidden;
    background: var(--ark-bg-card);
  }
  .radar-canvas {
    display: block;
    width: 100%;
    height: 210px;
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
  .mount-local-details {
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .mount-local-details summary {
    cursor: pointer;
    user-select: none;
  }
  .status-note {
    font-size: 12px;
    padding: 7px 11px;
    border-radius: var(--ark-radius-sm);
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
  }
</style>
