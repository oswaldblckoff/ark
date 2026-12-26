<script lang="ts">
  import { themeStore } from "./lib/theme.svelte";

  export interface GraphNode {
    node_id: string;
    kind: "document" | "concept" | "entity" | "place" | "personal_note";
    label: string;
    package_id: string | null;
    entry_path: string | null;
  }

  export interface GraphEdge {
    edge_id: number | null;
    from_id: string;
    to_id: string;
    relation: string;
    origin: string;
    status: "candidate" | "accepted" | "rejected";
    confidence: number | null;
    explanation: string;
  }

  export interface GraphSubgraph {
    center_id: string;
    nodes: GraphNode[];
    edges: GraphEdge[];
    truncated: boolean;
  }

  let {
    subgraph,
    onSelectNode,
    onReviewEdge,
  }: {
    subgraph: GraphSubgraph;
    onSelectNode: (node: GraphNode) => void;
    onReviewEdge: (edgeId: number, accept: boolean) => void;
  } = $props();

  let stageEl = $state<HTMLDivElement | null>(null);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let listMode = $state<boolean>(false);

  // Viewport CSS dimensions (synced via ResizeObserver for crisp HiDPI rendering)
  let viewWidth = $state(860);
  let viewHeight = $state(410);

  // Interactive camera & node drag state
  let panX = $state(0);
  let panY = $state(0);
  let zoom = $state(1);
  let manualCoords = $state<Record<string, { x: number; y: number }>>({});
  let hoveredNodeId = $state<string | null>(null);
  let isPanning = $state(false);
  let draggingNodeId = $state<string | null>(null);
  let lastCenterId = "";

  interface PositionedNode extends GraphNode {
    x: number;
    y: number;
  }

  // Reset camera & custom node offsets when the center topic changes
  $effect(() => {
    if (subgraph.center_id !== lastCenterId) {
      lastCenterId = subgraph.center_id;
      panX = 0;
      panY = 0;
      zoom = 1;
      manualCoords = {};
      hoveredNodeId = null;
    }
  });

  // Observe container size for razor-sharp HiDPI canvas sizing
  $effect(() => {
    if (!stageEl || listMode) return;
    const updateSize = () => {
      if (!stageEl) return;
      const rect = stageEl.getBoundingClientRect();
      if (rect.width > 40) viewWidth = Math.round(rect.width);
      if (rect.height > 40) viewHeight = Math.round(rect.height);
    };
    updateSize();
    const ro = new ResizeObserver(updateSize);
    ro.observe(stageEl);
    return () => ro.disconnect();
  });

  // Base layout in world coordinates centered around (0, 0)
  const positioned = $derived.by<PositionedNode[]>(() => {
    if (subgraph.nodes.length === 0) return [];

    const others = subgraph.nodes.filter((n) => n.node_id !== subgraph.center_id);
    const baseRadius = Math.min(viewWidth, viewHeight) * 0.32;

    return subgraph.nodes.map((node) => {
      const override = manualCoords[node.node_id];
      if (override) {
        return { ...node, x: override.x, y: override.y };
      }
      if (node.node_id === subgraph.center_id) {
        return { ...node, x: 0, y: 0 };
      }
      const idx = others.findIndex((o) => o.node_id === node.node_id);
      const total = Math.max(others.length, 1);
      const angle = (2 * Math.PI * Math.max(idx, 0)) / total - Math.PI / 2;
      const ring = total <= 8 ? baseRadius : idx % 2 === 0 ? baseRadius * 0.82 : baseRadius * 1.18;
      return {
        ...node,
        x: Math.cos(angle) * ring,
        y: Math.sin(angle) * (ring * 0.86),
      };
    });
  });

  const hoveredNode = $derived(
    hoveredNodeId ? positioned.find((n) => n.node_id === hoveredNodeId) ?? null : null,
  );

  function screenToWorld(clientX: number, clientY: number): { wx: number; wy: number } {
    if (!canvasEl) return { wx: 0, wy: 0 };
    const rect = canvasEl.getBoundingClientRect();
    const sx = clientX - rect.left;
    const sy = clientY - rect.top;
    const wx = (sx - viewWidth / 2 - panX) / zoom;
    const wy = (sy - viewHeight / 2 - panY) / zoom;
    return { wx, wy };
  }

  function findNodeAtWorld(wx: number, wy: number): PositionedNode | null {
    const hitRadius = 18 / Math.max(zoom, 0.5);
    for (let i = positioned.length - 1; i >= 0; i -= 1) {
      const n = positioned[i];
      if (Math.hypot(n.x - wx, n.y - wy) <= hitRadius) {
        return n;
      }
    }
    return null;
  }

  function adjustZoom(factor: number, focalScreenX?: number, focalScreenY?: number) {
    const prevZoom = zoom;
    const nextZoom = Math.min(3.2, Math.max(0.35, Number((prevZoom * factor).toFixed(3))));
    if (nextZoom === prevZoom) return;

    if (focalScreenX !== undefined && focalScreenY !== undefined) {
      const dx = focalScreenX - viewWidth / 2 - panX;
      const dy = focalScreenY - viewHeight / 2 - panY;
      const ratio = nextZoom / prevZoom;
      panX -= dx * (ratio - 1);
      panY -= dy * (ratio - 1);
    }
    zoom = nextZoom;
  }

  function resetCamera() {
    panX = 0;
    panY = 0;
    zoom = 1;
    manualCoords = {};
  }

  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    if (!canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const factor = e.deltaY < 0 ? 1.13 : 0.88;
    adjustZoom(factor, sx, sy);
  }

  function handlePointerDown(e: PointerEvent) {
    if (e.button !== 0 || !canvasEl) return;
    const { wx, wy } = screenToWorld(e.clientX, e.clientY);
    const hit = findNodeAtWorld(wx, wy);

    const startClientX = e.clientX;
    const startClientY = e.clientY;
    let movedDistance = 0;

    if (hit) {
      draggingNodeId = hit.node_id;
      const origX = hit.x;
      const origY = hit.y;

      const onMove = (ev: PointerEvent) => {
        const dx = ev.clientX - startClientX;
        const dy = ev.clientY - startClientY;
        movedDistance = Math.hypot(dx, dy);
        manualCoords = {
          ...manualCoords,
          [hit.node_id]: {
            x: origX + dx / zoom,
            y: origY + dy / zoom,
          },
        };
      };
      const onUp = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        draggingNodeId = null;
        if (movedDistance < 5) {
          onSelectNode(hit);
        }
      };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    } else {
      isPanning = true;
      const startPanX = panX;
      const startPanY = panY;

      const onMove = (ev: PointerEvent) => {
        panX = startPanX + (ev.clientX - startClientX);
        panY = startPanY + (ev.clientY - startClientY);
      };
      const onUp = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        isPanning = false;
      };
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onUp);
    }
  }

  function handlePointerMove(e: PointerEvent) {
    if (isPanning || draggingNodeId) return;
    const { wx, wy } = screenToWorld(e.clientX, e.clientY);
    const hit = findNodeAtWorld(wx, wy);
    hoveredNodeId = hit ? hit.node_id : null;
  }

  function drawCanvas() {
    if (!canvasEl) return;
    const ctx = canvasEl.getContext("2d");
    if (!ctx) return;

    const dpr = Math.max(1, window.devicePixelRatio || 1);
    const targetW = Math.round(viewWidth * dpr);
    const targetH = Math.round(viewHeight * dpr);
    if (canvasEl.width !== targetW || canvasEl.height !== targetH) {
      canvasEl.width = targetW;
      canvasEl.height = targetH;
    }

    const pal = themeStore.activePalette;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, viewWidth, viewHeight);

    // Subtle spatial dot matrix in background
    const step = Math.max(20, Math.round(32 * zoom));
    const offsetX = ((viewWidth / 2 + panX) % step + step) % step;
    const offsetY = ((viewHeight / 2 + panY) % step + step) % step;
    ctx.fillStyle = pal.line;
    for (let gx = offsetX; gx < viewWidth; gx += step) {
      for (let gy = offsetY; gy < viewHeight; gy += step) {
        ctx.fillRect(gx, gy, 1.3, 1.3);
      }
    }

    // Apply camera transform
    ctx.save();
    ctx.translate(viewWidth / 2 + panX, viewHeight / 2 + panY);
    ctx.scale(zoom, zoom);

    const byId = new Map(positioned.map((n) => [n.node_id, n]));

    // Draw edges
    for (const edge of subgraph.edges) {
      const a = byId.get(edge.from_id);
      const b = byId.get(edge.to_id);
      if (!a || !b) continue;

      const isConnectedToHover =
        hoveredNodeId !== null && (edge.from_id === hoveredNodeId || edge.to_id === hoveredNodeId);

      ctx.beginPath();
      if (edge.status === "candidate") {
        ctx.setLineDash([6 / zoom, 4 / zoom]);
        ctx.strokeStyle = pal.warn;
      } else {
        ctx.setLineDash([]);
        ctx.strokeStyle = isConnectedToHover ? pal.accent : pal.lineStrong;
      }
      ctx.lineWidth = (isConnectedToHover ? 2.3 : 1.4) / Math.pow(zoom, 0.35);
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }

    ctx.setLineDash([]);

    // Draw nodes and crisp vector labels
    for (const node of positioned) {
      const isCenter = node.node_id === subgraph.center_id;
      const isHovered = node.node_id === hoveredNodeId || node.node_id === draggingNodeId;
      const radius = isCenter ? 12 : isHovered ? 9.5 : 7.5;

      if (isCenter || isHovered) {
        ctx.beginPath();
        ctx.arc(node.x, node.y, radius + 5, 0, Math.PI * 2);
        ctx.fillStyle = pal.line;
        ctx.globalAlpha = 0.45;
        ctx.fill();
        ctx.globalAlpha = 1;
      }

      ctx.beginPath();
      ctx.arc(node.x, node.y, radius, 0, Math.PI * 2);
      ctx.fillStyle = isCenter
        ? pal.accent
        : node.kind === "personal_note"
          ? pal.ok
          : node.kind === "concept"
            ? pal.warn
            : pal.inkMuted;
      ctx.fill();

      ctx.lineWidth = 1.8 / Math.pow(zoom, 0.3);
      ctx.strokeStyle = pal.bgCard;
      ctx.stroke();

      const labelText = node.label.length > 34 ? `${node.label.slice(0, 33)}…` : node.label;
      ctx.font = isCenter
        ? '650 12.5px -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif'
        : isHovered
          ? '600 12px -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif'
          : '500 11.5px -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif';
      ctx.textAlign = "center";
      ctx.textBaseline = "bottom";

      // Subtle pill halo behind text for maximum legibility over edges
      const textMetrics = ctx.measureText(labelText);
      const padX = 5;
      const boxW = textMetrics.width + padX * 2;
      const boxH = 16;
      const boxY = node.y - radius - 20;
      ctx.fillStyle = pal.bgCard;
      ctx.globalAlpha = 0.86;
      ctx.fillRect(node.x - boxW / 2, boxY, boxW, boxH);
      ctx.globalAlpha = 1;

      ctx.fillStyle = pal.ink;
      ctx.fillText(labelText, node.x, node.y - radius - 6);
    }

    ctx.restore();
  }

  $effect(() => {
    positioned;
    viewWidth;
    viewHeight;
    panX;
    panY;
    zoom;
    hoveredNodeId;
    draggingNodeId;
    themeStore.activePalette;
    if (!listMode) drawCanvas();
  });
</script>

<div class="graph-wrap">
  <div class="graph-bar">
    <span class="legend">
      <b>{subgraph.nodes.length}</b> nodes · <b>{subgraph.edges.length}</b> links ·
      <span style="color:var(--ark-ink-muted)">━━ Explicit</span> ·
      <span style="color:var(--ark-warn)">╌╌ Candidate</span>
      <span class="hint">· Drag canvas to pan · Drag nodes to arrange · Scroll to zoom</span>
    </span>
    <button type="button" class="ark-btn" onclick={() => (listMode = !listMode)}>
      {listMode ? "Interactive Graph" : `Review Links (${subgraph.edges.length})`}
    </button>
  </div>

  {#if !listMode}
    <div bind:this={stageEl} class="canvas-stage">
      <canvas
        bind:this={canvasEl}
        style="width: 100%; height: {viewHeight}px;"
        class={[
          "graph-canvas",
          isPanning && "panning",
          hoveredNodeId !== null && "hover-node",
          draggingNodeId !== null && "dragging-node",
        ]}
        onwheel={handleWheel}
        onpointerdown={handlePointerDown}
        onpointermove={handlePointerMove}
        onpointerleave={() => (hoveredNodeId = null)}
      ></canvas>

      <div class="hud-controls">
        <button type="button" title="Zoom In" onclick={() => adjustZoom(1.2)}>+</button>
        <span class="ark-mono zoom-readout">{Math.round(zoom * 100)}%</span>
        <button type="button" title="Zoom Out" onclick={() => adjustZoom(0.83)}>−</button>
        <button type="button" title="Reset Camera & Layout" onclick={resetCamera}>Reset</button>
      </div>

      {#if hoveredNode}
        <div class="node-tooltip">
          <strong>{hoveredNode.label}</strong>
          <span class="ark-mono">
            {hoveredNode.kind.replace("_", " ")}
            {#if hoveredNode.package_id}
              · click to open · drag to move
            {:else}
              · click to center · drag to move
            {/if}
          </span>
        </div>
      {/if}
    </div>
  {:else}
    <ul class="edge-list">
      {#each subgraph.edges as edge}
        <li class="edge-card">
          <div class="edge-head">
            <strong>{edge.relation}</strong>
            <span class="ark-mono" style="font-size:11px;color:var(--ark-ink-muted)">
              {edge.origin} · {edge.status}
              {#if edge.confidence !== null}
                · {(edge.confidence * 100).toFixed(0)}%
              {/if}
            </span>
          </div>
          <p class="edge-why">{edge.explanation}</p>
          {#if edge.status === "candidate" && edge.edge_id !== null}
            <div class="edge-actions">
              <button
                type="button"
                class="ark-btn"
                style="color:var(--ark-ok)"
                onclick={() => onReviewEdge(edge.edge_id!, true)}
              >
                Accept Link
              </button>
              <button
                type="button"
                class="ark-btn"
                style="color:var(--ark-danger)"
                onclick={() => onReviewEdge(edge.edge_id!, false)}
              >
                Reject
              </button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .graph-wrap {
    display: grid;
    gap: 10px;
  }
  .graph-bar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    font-size: 12.5px;
  }
  .hint {
    color: var(--ark-ink-muted);
    font-size: 11.5px;
  }
  .canvas-stage {
    position: relative;
    width: 100%;
    height: 410px;
    border-radius: var(--ark-radius);
    overflow: hidden;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
  }
  .graph-canvas {
    display: block;
    cursor: grab;
    touch-action: none;
    user-select: none;
  }
  .graph-canvas.panning,
  .graph-canvas.dragging-node {
    cursor: grabbing;
  }
  .graph-canvas.hover-node {
    cursor: pointer;
  }
  .hud-controls {
    position: absolute;
    right: 10px;
    bottom: 10px;
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 4px 6px;
    background: color-mix(in srgb, var(--ark-bg-elev) 92%, transparent);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    box-shadow: 0 8px 20px rgba(0, 0, 0, 0.16);
  }
  .hud-controls button {
    padding: 3px 8px;
    font-size: 12px;
    font-weight: 600;
    border: 1px solid var(--ark-line);
    background: var(--ark-bg-card);
    border-radius: 5px;
  }
  .zoom-readout {
    font-size: 11px;
    min-width: 40px;
    text-align: center;
    color: var(--ark-ink-muted);
  }
  .node-tooltip {
    position: absolute;
    left: 12px;
    bottom: 10px;
    padding: 6px 10px;
    background: color-mix(in srgb, var(--ark-bg-elev) 94%, transparent);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    display: grid;
    gap: 2px;
    font-size: 12px;
    pointer-events: none;
    max-width: 65%;
  }
  .node-tooltip span {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
    text-transform: capitalize;
  }
  .edge-list {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 8px;
  }
  .edge-card {
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    padding: 10px 12px;
  }
  .edge-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  .edge-why {
    margin: 4px 0 0;
    font-size: 12.5px;
    color: var(--ark-ink-muted);
  }
  .edge-actions {
    display: flex;
    gap: 6px;
    margin-top: 8px;
  }
</style>
