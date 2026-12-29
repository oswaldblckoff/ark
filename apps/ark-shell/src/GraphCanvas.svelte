<script lang="ts">
  import { themeStore } from "./lib/theme.svelte";
  import type { MotionTier } from "./lib/types";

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
    motionTier = "essential",
    onSelectNode,
    onReviewEdge,
  }: {
    subgraph: GraphSubgraph;
    motionTier?: MotionTier;
    onSelectNode: (node: GraphNode) => void;
    onReviewEdge: (edgeId: number, accept: boolean) => void;
  } = $props();

  let stageEl = $state<HTMLDivElement | null>(null);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let listMode = $state<boolean>(false);

  // Viewport CSS dimensions (synced via ResizeObserver for crisp HiDPI rendering)
  let viewWidth = $state(860);
  let viewHeight = $state(420);

  // Interactive camera state
  let panX = $state(0);
  let panY = $state(0);
  let zoom = $state(1);
  let hoveredNodeId = $state<string | null>(null);
  let isPanning = $state(false);
  let draggingNodeId = $state<string | null>(null);
  let physicsAwake = $state(false);

  // Internal mutable physics simulation arrays (outside reactive runes for smooth 60fps!)
  interface SimNode extends GraphNode {
    x: number;
    y: number;
    vx: number;
    vy: number;
    pinned: boolean;
  }

  let simNodes: SimNode[] = [];
  let simMap = new Map<string, SimNode>();
  let rafId: number | null = null;
  let lastGraphSig = "";
  // D3-style simulated annealing temperature — guarantees smooth settling with ZERO jitter!
  let alpha = 0;

  function syncSimulationFromSubgraph() {
    const sig = `${subgraph.center_id}|${subgraph.nodes.map((n) => n.node_id).sort().join(",")}|${subgraph.edges.length}`;
    if (sig === lastGraphSig && simNodes.length === subgraph.nodes.length) {
      return;
    }
    const isNewCenter = !lastGraphSig.startsWith(`${subgraph.center_id}|`);
    lastGraphSig = sig;

    const prevMap = simMap;
    const nextNodes: SimNode[] = [];
    const nextMap = new Map<string, SimNode>();
    const others = subgraph.nodes.filter((n) => n.node_id !== subgraph.center_id);
    const total = Math.max(others.length, 1);
    const baseRadius = Math.min(viewWidth, viewHeight) * 0.28;

    subgraph.nodes.forEach((node) => {
      const prev = prevMap.get(node.node_id);
      if (prev && !isNewCenter) {
        const reused: SimNode = {
          ...node,
          x: prev.x,
          y: prev.y,
          vx: prev.vx,
          vy: prev.vy,
          pinned: prev.pinned,
        };
        nextNodes.push(reused);
        nextMap.set(node.node_id, reused);
        return;
      }

      if (node.node_id === subgraph.center_id) {
        const centerNode: SimNode = { ...node, x: 0, y: 0, vx: 0, vy: 0, pinned: false };
        nextNodes.push(centerNode);
        nextMap.set(node.node_id, centerNode);
        return;
      }

      const idx = others.findIndex((o) => o.node_id === node.node_id);
      const angle = (2 * Math.PI * Math.max(idx, 0)) / total - Math.PI / 2;
      const r = total <= 6 ? baseRadius : idx % 2 === 0 ? baseRadius * 0.85 : baseRadius * 1.25;
      const n: SimNode = {
        ...node,
        x: Math.cos(angle) * r,
        y: Math.sin(angle) * r * 0.82,
        vx: 0,
        vy: 0,
        pinned: false,
      };
      nextNodes.push(n);
      nextMap.set(node.node_id, n);
    });

    simNodes = nextNodes;
    simMap = nextMap;

    if (isNewCenter) {
      panX = 0;
      panY = 0;
      zoom = 1;
      hoveredNodeId = null;
    }

    if (motionTier === "off") {
      // Settle statically without burning animation frames in Eco mode
      alpha = 1.0;
      for (let i = 0; i < 120; i += 1) {
        stepPhysics();
      }
      alpha = 0;
      fitAllNodes(false);
      drawCanvas();
    } else {
      wakePhysics(1.0);
    }
  }

  /**
   * Softened force-directed physics with simulated annealing (`alpha` cooling):
   * - Softened Coulomb repulsion prevents explosion when nodes overlap
   * - Hooke's law springs pull linked clusters together smoothly
   * - Strong velocity damping + alpha decay guarantees complete stillness in ~1.2s (0% idle CPU)
   */
  function stepPhysics(): number {
    const count = simNodes.length;
    if (count === 0) return 0;

    const springRestLength = count > 45 ? 105 : 122;
    const springK = 0.036 * alpha;
    const centerGravity = (count > 45 ? 0.0055 : 0.0085) * alpha;
    const damping = 0.76;
    const maxSpeed = 12;

    // 1. Softened repulsion between all pairs (never explodes at small distances)
    for (let i = 0; i < count; i += 1) {
      const a = simNodes[i];
      for (let j = i + 1; j < count; j += 1) {
        const b = simNodes[j];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let distSq = dx * dx + dy * dy;
        if (distSq < 1) {
          dx = (i % 2 === 0 ? 1 : -1) * 1.5;
          dy = (j % 2 === 0 ? -1 : 1) * 1.5;
          distSq = dx * dx + dy * dy;
        }
        const dist = Math.sqrt(distSq);
        const force = Math.min(10, 3200 / (distSq + 700)) * alpha;
        const fx = (dx / dist) * force;
        const fy = (dy / dist) * force;

        if (!a.pinned && a.node_id !== draggingNodeId) {
          a.vx -= fx;
          a.vy -= fy;
        }
        if (!b.pinned && b.node_id !== draggingNodeId) {
          b.vx += fx;
          b.vy += fy;
        }
      }
    }

    // 2. Hooke's law spring attraction along every edge
    for (const edge of subgraph.edges) {
      const a = simMap.get(edge.from_id);
      const b = simMap.get(edge.to_id);
      if (!a || !b) continue;
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const dist = Math.max(Math.hypot(dx, dy), 0.1);
      const stretch = dist - springRestLength;
      const k = edge.status === "candidate" ? springK * 0.65 : springK;
      const fx = (dx / dist) * stretch * k;
      const fy = (dy / dist) * stretch * k;

      if (!a.pinned && a.node_id !== draggingNodeId) {
        a.vx += fx;
        a.vy += fy;
      }
      if (!b.pinned && b.node_id !== draggingNodeId) {
        b.vx -= fx;
        b.vy -= fy;
      }
    }

    // 3. Soft center pull & velocity integration
    let totalEnergy = 0;
    for (const n of simNodes) {
      if (n.pinned || n.node_id === draggingNodeId) {
        n.vx = 0;
        n.vy = 0;
        continue;
      }
      const pull = n.node_id === subgraph.center_id ? centerGravity * 1.8 : centerGravity;
      n.vx -= n.x * pull;
      n.vy -= n.y * pull;

      n.vx *= damping;
      n.vy *= damping;

      const speed = Math.hypot(n.vx, n.vy);
      if (speed > maxSpeed) {
        n.vx = (n.vx / speed) * maxSpeed;
        n.vy = (n.vy / speed) * maxSpeed;
      }

      n.x += n.vx;
      n.y += n.vy;
      totalEnergy += speed * speed;
    }

    if (draggingNodeId === null) {
      alpha *= 0.945;
    } else {
      alpha = Math.max(alpha, 0.18);
    }

    return totalEnergy;
  }

  function tickLoop() {
    rafId = null;
    if (listMode) {
      physicsAwake = false;
      alpha = 0;
      return;
    }
    const energy = stepPhysics();
    drawCanvas();

    if (draggingNodeId !== null || (alpha > 0.015 && energy > 0.02)) {
      physicsAwake = true;
      rafId = requestAnimationFrame(tickLoop);
    } else {
      alpha = 0;
      for (const n of simNodes) {
        n.vx = 0;
        n.vy = 0;
      }
      physicsAwake = false;
    }
  }

  function wakePhysics(targetAlpha = 0.35) {
    if (motionTier === "off") {
      alpha = targetAlpha;
      stepPhysics();
      alpha = 0;
      drawCanvas();
      return;
    }
    alpha = Math.max(alpha, targetAlpha);
    if (rafId === null && !listMode) {
      physicsAwake = true;
      rafId = requestAnimationFrame(tickLoop);
    }
  }

  function fitAllNodes(redraw = true) {
    if (simNodes.length === 0) return;
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    for (const n of simNodes) {
      if (n.x < minX) minX = n.x;
      if (n.x > maxX) maxX = n.x;
      if (n.y < minY) minY = n.y;
      if (n.y > maxY) maxY = n.y;
    }
    const spanW = Math.max(120, maxX - minX + 120);
    const spanH = Math.max(100, maxY - minY + 100);
    const fitZoom = Math.min(1.8, Math.max(0.28, Math.min(viewWidth / spanW, viewHeight / spanH)));
    zoom = Number(fitZoom.toFixed(3));
    panX = -((minX + maxX) / 2) * zoom;
    panY = -((minY + maxY) / 2) * zoom;
    if (redraw) drawCanvas();
  }

  function screenToWorld(clientX: number, clientY: number): { wx: number; wy: number } {
    if (!canvasEl) return { wx: 0, wy: 0 };
    const rect = canvasEl.getBoundingClientRect();
    const sx = clientX - rect.left;
    const sy = clientY - rect.top;
    return {
      wx: (sx - viewWidth / 2 - panX) / zoom,
      wy: (sy - viewHeight / 2 - panY) / zoom,
    };
  }

  function findNodeAtWorld(wx: number, wy: number): SimNode | null {
    const hitRadius = 18 / Math.max(zoom, 0.5);
    for (let i = simNodes.length - 1; i >= 0; i -= 1) {
      const n = simNodes[i];
      if (Math.hypot(n.x - wx, n.y - wy) <= hitRadius) {
        return n;
      }
    }
    return null;
  }

  function adjustZoom(factor: number, focalScreenX?: number, focalScreenY?: number) {
    const prevZoom = zoom;
    const nextZoom = Math.min(3.2, Math.max(0.32, Number((prevZoom * factor).toFixed(3))));
    if (nextZoom === prevZoom) return;

    if (focalScreenX !== undefined && focalScreenY !== undefined) {
      const dx = focalScreenX - viewWidth / 2 - panX;
      const dy = focalScreenY - viewHeight / 2 - panY;
      const ratio = nextZoom / prevZoom;
      panX -= dx * (ratio - 1);
      panY -= dy * (ratio - 1);
    }
    zoom = nextZoom;
    drawCanvas();
  }

  function resetCameraAndReheat() {
    panX = 0;
    panY = 0;
    zoom = 1;
    const others = simNodes.filter((n) => n.node_id !== subgraph.center_id);
    const baseRadius = Math.min(viewWidth, viewHeight) * 0.28;
    simNodes.forEach((n) => {
      n.pinned = false;
      n.vx = 0;
      n.vy = 0;
      if (n.node_id === subgraph.center_id) {
        n.x = 0;
        n.y = 0;
      } else {
        const idx = others.findIndex((o) => o.node_id === n.node_id);
        const angle = (2 * Math.PI * Math.max(idx, 0)) / Math.max(others.length, 1) - Math.PI / 2;
        n.x = Math.cos(angle) * baseRadius;
        n.y = Math.sin(angle) * baseRadius * 0.82;
      }
    });
    if (motionTier === "off") {
      alpha = 1.0;
      for (let i = 0; i < 100; i += 1) stepPhysics();
      alpha = 0;
      fitAllNodes(false);
      drawCanvas();
    } else {
      wakePhysics(0.9);
    }
  }

  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    if (!canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    adjustZoom(e.deltaY < 0 ? 1.14 : 0.87, sx, sy);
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
      hit.vx = 0;
      hit.vy = 0;
      const origX = hit.x;
      const origY = hit.y;
      wakePhysics();

      const onMove = (ev: PointerEvent) => {
        const dx = ev.clientX - startClientX;
        const dy = ev.clientY - startClientY;
        movedDistance = Math.hypot(dx, dy);
        hit.x = origX + dx / zoom;
        hit.y = origY + dy / zoom;
        // Keep physics alive so linked nodes stretch and trail smoothly!
        wakePhysics();
      };
      const onUp = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        draggingNodeId = null;
        if (movedDistance < 5) {
          onSelectNode(hit);
        } else {
          // Release cleanly with spring elasticity
          wakePhysics();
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
        drawCanvas();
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
    const nextId = hit ? hit.node_id : null;
    if (nextId !== hoveredNodeId) {
      hoveredNodeId = nextId;
      drawCanvas();
    }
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
    const offsetX = (((viewWidth / 2 + panX) % step) + step) % step;
    const offsetY = (((viewHeight / 2 + panY) % step) + step) % step;
    ctx.fillStyle = pal.line;
    for (let gx = offsetX; gx < viewWidth; gx += step) {
      for (let gy = offsetY; gy < viewHeight; gy += step) {
        ctx.fillRect(gx, gy, 1.3, 1.3);
      }
    }

    ctx.save();
    ctx.translate(viewWidth / 2 + panX, viewHeight / 2 + panY);
    ctx.scale(zoom, zoom);

    const activeFocusId = draggingNodeId ?? hoveredNodeId;

    // Draw edges
    for (const edge of subgraph.edges) {
      const a = simMap.get(edge.from_id);
      const b = simMap.get(edge.to_id);
      if (!a || !b) continue;

      const isConnected =
        activeFocusId !== null && (edge.from_id === activeFocusId || edge.to_id === activeFocusId);

      ctx.beginPath();
      if (edge.status === "candidate") {
        ctx.setLineDash([6 / zoom, 4 / zoom]);
        ctx.strokeStyle = pal.warn;
      } else {
        ctx.setLineDash([]);
        ctx.strokeStyle = isConnected ? pal.accent : pal.lineStrong;
      }
      ctx.globalAlpha = activeFocusId && !isConnected ? 0.28 : 1;
      ctx.lineWidth = (isConnected ? 2.4 : 1.45) / Math.pow(zoom, 0.35);
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }

    ctx.setLineDash([]);
    ctx.globalAlpha = 1;

    // Draw nodes and crisp vector labels
    for (const node of simNodes) {
      const isCenter = node.node_id === subgraph.center_id;
      const isActive = node.node_id === hoveredNodeId || node.node_id === draggingNodeId;
      const radius = isCenter ? 12.5 : isActive ? 10 : 7.8;

      // Soft halo for center or active dragged node
      if (isCenter || isActive) {
        ctx.beginPath();
        ctx.arc(node.x, node.y, radius + 6, 0, Math.PI * 2);
        ctx.fillStyle = isCenter ? pal.accent : pal.lineStrong;
        ctx.globalAlpha = 0.22;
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
        : isActive
          ? '600 12px -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif'
          : '500 11.5px -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif';
      ctx.textAlign = "center";
      ctx.textBaseline = "bottom";

      const metrics = ctx.measureText(labelText);
      const padX = 5;
      const boxW = metrics.width + padX * 2;
      const boxH = 16;
      const boxY = node.y - radius - 20;
      ctx.fillStyle = pal.bgCard;
      ctx.globalAlpha = 0.88;
      ctx.fillRect(node.x - boxW / 2, boxY, boxW, boxH);
      ctx.globalAlpha = 1;

      ctx.fillStyle = pal.ink;
      ctx.fillText(labelText, node.x, node.y - radius - 6);
    }

    ctx.restore();
  }

  const hoveredNode = $derived(hoveredNodeId ? simMap.get(hoveredNodeId) ?? null : null);

  // Sync physics whenever subgraph or container dimensions change
  $effect(() => {
    subgraph;
    motionTier;
    syncSimulationFromSubgraph();
  });

  $effect(() => {
    themeStore.activePalette;
    viewWidth;
    viewHeight;
    if (!listMode) drawCanvas();
  });

  // Observe container size for razor-sharp HiDPI sizing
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
    return () => {
      ro.disconnect();
      if (rafId !== null) {
        cancelAnimationFrame(rafId);
        rafId = null;
      }
    };
  });
</script>

<div class="graph-wrap">
  <div class="graph-bar">
    <span class="legend">
      <b>{subgraph.nodes.length}</b> nodes · <b>{subgraph.edges.length}</b> links ·
      <span class="dot-key" style="background:var(--ark-ok)"></span> Personal Notes ·
      <span class="dot-key" style="background:var(--ark-warn)"></span> Concepts ·
      <span class="dot-key" style="background:var(--ark-ink-muted)"></span> Archives
      {#if physicsAwake}
        <span class="live-chip ark-mono">PHYSICS</span>
      {/if}
    </span>
    <button type="button" class="ark-btn" onclick={() => (listMode = !listMode)}>
      {listMode ? "Physics Graph" : `Review Links (${subgraph.edges.length})`}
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
        onpointerleave={() => {
          hoveredNodeId = null;
          drawCanvas();
        }}
      ></canvas>

      <div class="drag-hint">
        Grab any node — connected nodes pull together with spring physics · Scroll to zoom
      </div>

      <div class="hud-controls">
        <button type="button" title="Fit Entire Graph to Screen" onclick={() => fitAllNodes(true)}>
          Fit All
        </button>
        <button type="button" title="Zoom In" onclick={() => adjustZoom(1.2)}>+</button>
        <span class="ark-mono zoom-readout">{Math.round(zoom * 100)}%</span>
        <button type="button" title="Zoom Out" onclick={() => adjustZoom(0.83)}>−</button>
        <button type="button" title="Reset Camera & Spring Layout" onclick={resetCameraAndReheat}>
          Reset
        </button>
      </div>

      {#if hoveredNode}
        <div class="node-tooltip">
          <strong>{hoveredNode.label}</strong>
          <span class="ark-mono">
            {hoveredNode.kind.replace("_", " ")} · drag to pull neighbors · click to focus/open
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
    font-size: 12px;
  }
  .legend {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 5px;
    color: var(--ark-ink-muted);
  }
  .legend b {
    color: var(--ark-ink);
  }
  .dot-key {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    display: inline-block;
    margin-left: 4px;
  }
  .live-chip {
    font-size: 9.5px;
    padding: 1px 6px;
    margin-left: 5px;
    border-radius: 99px;
    background: color-mix(in srgb, var(--ark-ok) 16%, var(--ark-bg-card));
    color: var(--ark-ok);
    font-weight: 700;
  }
  .canvas-stage {
    position: relative;
    width: 100%;
    height: 420px;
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
  .drag-hint {
    position: absolute;
    left: 12px;
    top: 10px;
    font-size: 11px;
    color: var(--ark-ink-muted);
    background: color-mix(in srgb, var(--ark-bg-elev) 82%, transparent);
    padding: 3px 8px;
    border-radius: 5px;
    pointer-events: none;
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
