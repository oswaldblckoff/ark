<script lang="ts">
  import ArkIcon from "./components/ArkIcon.svelte";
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

  type LabelVisibilityMode = "smart" | "all" | "hover";

  interface GraphDisplayPrefs {
    labelMode: LabelVisibilityMode;
    collapseMirrorConcepts: boolean;
    showOrphans: boolean;
    showEdgeLabels: boolean;
    nodeSizeScale: number;
    spacingScale: number;
  }

  const DISPLAY_STORAGE_KEY = "ark.graph.display.v1";

  function loadDisplayPrefs(): GraphDisplayPrefs {
    const defaults: GraphDisplayPrefs = {
      labelMode: "smart",
      collapseMirrorConcepts: true,
      showOrphans: true,
      showEdgeLabels: false,
      nodeSizeScale: 1.0,
      spacingScale: 1.0,
    };
    try {
      const raw = localStorage.getItem(DISPLAY_STORAGE_KEY);
      if (!raw) return defaults;
      return { ...defaults, ...(JSON.parse(raw) as Partial<GraphDisplayPrefs>) };
    } catch {
      return defaults;
    }
  }

  let {
    subgraph,
    isGlobalOverview = false,
    maxNodes = 220,
    motionTier = "essential",
    onSelectNode,
    onOpenDocument,
    onChangeMaxNodes,
    onReviewEdge,
  }: {
    subgraph: GraphSubgraph;
    isGlobalOverview?: boolean;
    maxNodes?: number;
    motionTier?: MotionTier;
    onSelectNode: (node: GraphNode) => void;
    onOpenDocument?: (node: GraphNode) => void;
    onChangeMaxNodes?: (nextMax: number) => void;
    onReviewEdge: (edgeId: number, accept: boolean) => void;
  } = $props();

  let prefs = $state<GraphDisplayPrefs>(loadDisplayPrefs());
  let showDisplayPanel = $state(false);
  let stageEl = $state<HTMLDivElement | null>(null);
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let listMode = $state<boolean>(false);

  let viewWidth = $state(860);
  let viewHeight = $state(480);

  let panX = $state(0);
  let panY = $state(0);
  let zoom = $state(1);
  let hoveredNodeId = $state<string | null>(null);
  let isPanning = $state(false);
  let draggingNodeId = $state<string | null>(null);
  let physicsAwake = $state(false);

  function saveDisplayPrefs() {
    try {
      localStorage.setItem(DISPLAY_STORAGE_KEY, JSON.stringify(prefs));
    } catch {}
    drawCanvas();
  }

  function normTitle(s: string): string {
    return s.trim().toLowerCase().replace(/[_\s]+/g, " ");
  }

  /**
   * Declutters raw graph data according to user display toggles:
   * - Optionally collapses 1-to-1 mirror Concept nodes that only repeat a single document's own title
   * - Optionally hides isolated 0-link nodes so connected clusters stand out cleanly
   */
  const displayGraph = $derived.by<{
    nodes: GraphNode[];
    edges: GraphEdge[];
    degrees: Map<string, number>;
  }>(() => {
    const rawNodeMap = new Map<string, GraphNode>();
    for (const n of subgraph.nodes) rawNodeMap.set(n.node_id, n);

    const adj = new Map<string, Set<string>>();
    for (const n of subgraph.nodes) adj.set(n.node_id, new Set());
    for (const e of subgraph.edges) {
      if (rawNodeMap.has(e.from_id) && rawNodeMap.has(e.to_id)) {
        adj.get(e.from_id)?.add(e.to_id);
        adj.get(e.to_id)?.add(e.from_id);
      }
    }

    const hiddenIds = new Set<string>();

    if (prefs.collapseMirrorConcepts) {
      for (const n of subgraph.nodes) {
        if (n.kind !== "concept") continue;
        if (!isGlobalOverview && n.node_id === subgraph.center_id) continue;
        const neighbors = adj.get(n.node_id);
        if (!neighbors || neighbors.size !== 1) continue;
        const soleId = Array.from(neighbors)[0];
        const soleNode = rawNodeMap.get(soleId);
        if (
          soleNode &&
          (soleNode.kind === "document" || soleNode.kind === "personal_note") &&
          normTitle(soleNode.label) === normTitle(n.label)
        ) {
          hiddenIds.add(n.node_id);
        }
      }
    }

    let activeEdges = subgraph.edges.filter(
      (e) =>
        rawNodeMap.has(e.from_id) &&
        rawNodeMap.has(e.to_id) &&
        !hiddenIds.has(e.from_id) &&
        !hiddenIds.has(e.to_id),
    );

    const degrees = new Map<string, number>();
    for (const n of subgraph.nodes) {
      if (!hiddenIds.has(n.node_id)) degrees.set(n.node_id, 0);
    }
    for (const e of activeEdges) {
      degrees.set(e.from_id, (degrees.get(e.from_id) ?? 0) + 1);
      degrees.set(e.to_id, (degrees.get(e.to_id) ?? 0) + 1);
    }

    if (!prefs.showOrphans && subgraph.nodes.length > 1) {
      for (const [id, deg] of degrees) {
        if (deg === 0 && (isGlobalOverview || id !== subgraph.center_id)) {
          hiddenIds.add(id);
        }
      }
      activeEdges = activeEdges.filter(
        (e) => !hiddenIds.has(e.from_id) && !hiddenIds.has(e.to_id),
      );
    }

    const activeNodes = subgraph.nodes.filter((n) => !hiddenIds.has(n.node_id));
    return { nodes: activeNodes, edges: activeEdges, degrees };
  });

  interface SimNode extends GraphNode {
    x: number;
    y: number;
    vx: number;
    vy: number;
    pinned: boolean;
    degree: number;
  }

  let simNodes: SimNode[] = [];
  let simMap = new Map<string, SimNode>();
  let rafId: number | null = null;
  let lastGraphSig = "";
  let alpha = 0;

  function syncSimulationFromSubgraph() {
    const g = displayGraph;
    const modeTag = isGlobalOverview ? "GLOBAL" : subgraph.center_id;
    const sig = `${modeTag}|${g.nodes.map((n) => n.node_id).sort().join(",")}|${g.edges.length}`;
    if (sig === lastGraphSig && simNodes.length === g.nodes.length) {
      return;
    }
    const isNewModeOrCenter = !lastGraphSig.startsWith(`${modeTag}|`);
    lastGraphSig = sig;

    const prevMap = simMap;
    const nextNodes: SimNode[] = [];
    const nextMap = new Map<string, SimNode>();
    const total = Math.max(g.nodes.length, 1);
    const spiralStep = 36 * prefs.spacingScale;
    const goldenAngle = 2.399963229728653;

    g.nodes.forEach((node, idx) => {
      const deg = g.degrees.get(node.node_id) ?? 0;
      const prev = prevMap.get(node.node_id);
      if (prev && !isNewModeOrCenter) {
        const reused: SimNode = {
          ...node,
          x: prev.x,
          y: prev.y,
          vx: prev.vx,
          vy: prev.vy,
          pinned: prev.pinned,
          degree: deg,
        };
        nextNodes.push(reused);
        nextMap.set(node.node_id, reused);
        return;
      }

      if (!isGlobalOverview && node.node_id === subgraph.center_id) {
        const centerNode: SimNode = {
          ...node,
          x: 0,
          y: 0,
          vx: 0,
          vy: 0,
          pinned: false,
          degree: deg,
        };
        nextNodes.push(centerNode);
        nextMap.set(node.node_id, centerNode);
        return;
      }

      let x = 0;
      let y = 0;
      if (isGlobalOverview || total > 16) {
        // Golden-angle phyllotaxis spiral distributes 20..500 nodes evenly without ring clumping
        const r = spiralStep * Math.sqrt(idx + 1);
        const theta = idx * goldenAngle;
        x = Math.cos(theta) * r;
        y = Math.sin(theta) * r * 0.85;
      } else {
        const baseRadius = Math.min(viewWidth, viewHeight) * 0.28 * prefs.spacingScale;
        const angle = (2 * Math.PI * idx) / total - Math.PI / 2;
        const r = idx % 2 === 0 ? baseRadius * 0.88 : baseRadius * 1.22;
        x = Math.cos(angle) * r;
        y = Math.sin(angle) * r * 0.84;
      }

      const n: SimNode = {
        ...node,
        x,
        y,
        vx: 0,
        vy: 0,
        pinned: false,
        degree: deg,
      };
      nextNodes.push(n);
      nextMap.set(node.node_id, n);
    });

    simNodes = nextNodes;
    simMap = nextMap;

    if (isNewModeOrCenter) {
      hoveredNodeId = null;
      // Pre-settle 45 ticks synchronously so initial layout opens already organized & fitted!
      alpha = 1.0;
      for (let i = 0; i < 45; i += 1) {
        stepPhysics();
      }
      fitAllNodes(false);
    }

    if (motionTier === "off") {
      alpha = 0.8;
      for (let i = 0; i < 80; i += 1) {
        stepPhysics();
      }
      alpha = 0;
      fitAllNodes(false);
      drawCanvas();
    } else {
      wakePhysics(0.65);
    }
  }

  function stepPhysics(): number {
    const count = simNodes.length;
    if (count === 0) return 0;

    const sp = prefs.spacingScale;
    const springRestLength = (count > 60 ? 96 : 118) * sp;
    const repulsionStrength = 3400 * sp * sp;
    const springK = 0.036 * alpha;
    const centerGravity = (isGlobalOverview ? 0.0042 : count > 45 ? 0.0055 : 0.0085) * alpha;
    const damping = 0.75;
    const maxSpeed = 13;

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
        const force = Math.min(11, repulsionStrength / (distSq + 680)) * alpha;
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

    for (const edge of displayGraph.edges) {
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

    let totalEnergy = 0;
    for (const n of simNodes) {
      if (n.pinned || n.node_id === draggingNodeId) {
        n.vx = 0;
        n.vy = 0;
        continue;
      }
      const pull =
        !isGlobalOverview && n.node_id === subgraph.center_id
          ? centerGravity * 1.8
          : centerGravity;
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
      alpha *= 0.942;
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
      for (let i = 0; i < 35; i += 1) stepPhysics();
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
    const spanW = Math.max(140, maxX - minX + 140);
    const spanH = Math.max(120, maxY - minY + 120);
    const fitZoom = Math.min(1.65, Math.max(0.18, Math.min(viewWidth / spanW, viewHeight / spanH)));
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
    const hitRadius = (16 * prefs.nodeSizeScale) / Math.max(zoom, 0.45);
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
    const nextZoom = Math.min(3.8, Math.max(0.16, Number((prevZoom * factor).toFixed(3))));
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
    lastGraphSig = "";
    syncSimulationFromSubgraph();
    fitAllNodes(true);
  }

  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    if (!canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    adjustZoom(e.deltaY < 0 ? 1.14 : 0.87, sx, sy);
  }

  function handleDoubleClick(e: MouseEvent) {
    if (!onOpenDocument || !canvasEl) return;
    const { wx, wy } = screenToWorld(e.clientX, e.clientY);
    const hit = findNodeAtWorld(wx, wy);
    if (hit) {
      onOpenDocument(hit);
    }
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
        wakePhysics();
      };
      const onUp = () => {
        window.removeEventListener("pointermove", onMove);
        window.removeEventListener("pointerup", onUp);
        draggingNodeId = null;
        if (movedDistance < 5) {
          onSelectNode(hit);
        } else {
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
    const step = Math.max(20, Math.round(32 * Math.max(0.5, zoom)));
    const offsetX = (((viewWidth / 2 + panX) % step) + step) % step;
    const offsetY = (((viewHeight / 2 + panY) % step) + step) % step;
    ctx.fillStyle = pal.line;
    for (let gx = offsetX; gx < viewWidth; gx += step) {
      for (let gy = offsetY; gy < viewHeight; gy += step) {
        ctx.fillRect(gx, gy, 1.3, 1.3);
      }
    }

    const activeFocusId = draggingNodeId ?? hoveredNodeId;
    const focusNeighborIds = new Set<string>();
    if (activeFocusId) {
      focusNeighborIds.add(activeFocusId);
      for (const edge of displayGraph.edges) {
        if (edge.from_id === activeFocusId) focusNeighborIds.add(edge.to_id);
        else if (edge.to_id === activeFocusId) focusNeighborIds.add(edge.from_id);
      }
    }

    ctx.save();
    ctx.translate(viewWidth / 2 + panX, viewHeight / 2 + panY);
    ctx.scale(zoom, zoom);

    // 1. Draw edges (and optional relation labels)
    for (const edge of displayGraph.edges) {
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
      ctx.globalAlpha = activeFocusId && !isConnected ? 0.18 : 0.85;
      ctx.lineWidth = (isConnected ? 2.3 : 1.3) / Math.pow(Math.max(zoom, 0.35), 0.35);
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();

      if (prefs.showEdgeLabels && (isConnected || zoom >= 1.15)) {
        const mx = (a.x + b.x) / 2;
        const my = (a.y + b.y) / 2;
        ctx.setLineDash([]);
        ctx.globalAlpha = isConnected ? 0.95 : 0.68;
        ctx.font = `${Math.round(10 / Math.max(0.75, Math.min(zoom, 1.3)))}px ui-monospace, monospace`;
        ctx.fillStyle = pal.inkMuted;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(edge.relation, mx, my - 4 / zoom);
      }
    }

    ctx.setLineDash([]);
    ctx.globalAlpha = 1;

    // 2. Draw node circles
    const sizeScale = prefs.nodeSizeScale;
    for (const node of simNodes) {
      const isCenter = !isGlobalOverview && node.node_id === subgraph.center_id;
      const isActive = node.node_id === hoveredNodeId || node.node_id === draggingNodeId;
      const isNeighbor = focusNeighborIds.has(node.node_id);
      const degBoost = Math.min(4.2, Math.sqrt(node.degree) * 0.85);
      const baseR = isCenter ? 11.5 : isActive ? 9.6 : 5.8 + degBoost;
      const radius = baseR * sizeScale;

      ctx.globalAlpha = activeFocusId && !isNeighbor ? 0.28 : 1;

      if (isCenter || isActive) {
        ctx.beginPath();
        ctx.arc(node.x, node.y, radius + 5.5, 0, Math.PI * 2);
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

      ctx.lineWidth = 1.6 / Math.pow(Math.max(zoom, 0.35), 0.3);
      ctx.strokeStyle = pal.bgCard;
      ctx.stroke();
    }

    ctx.restore();

    // 3. Draw crisp screen-space text labels (never blurry or giant/tiny when zooming, with Smart anti-overlap!)
    if (prefs.labelMode === "hover" && !activeFocusId) {
      return;
    }

    const candidates = [...simNodes].sort((a, b) => {
      const aActive = a.node_id === activeFocusId ? 1 : 0;
      const bActive = b.node_id === activeFocusId ? 1 : 0;
      if (aActive !== bActive) return bActive - aActive;

      const aCenter = !isGlobalOverview && a.node_id === subgraph.center_id ? 1 : 0;
      const bCenter = !isGlobalOverview && b.node_id === subgraph.center_id ? 1 : 0;
      if (aCenter !== bCenter) return bCenter - aCenter;

      const aNeigh = focusNeighborIds.has(a.node_id) ? 1 : 0;
      const bNeigh = focusNeighborIds.has(b.node_id) ? 1 : 0;
      if (aNeigh !== bNeigh) return bNeigh - aNeigh;

      const aNote = a.kind === "personal_note" ? 1 : 0;
      const bNote = b.kind === "personal_note" ? 1 : 0;
      if (aNote !== bNote) return bNote - aNote;

      return b.degree - a.degree;
    });

    interface ScreenRect {
      x1: number;
      y1: number;
      x2: number;
      y2: number;
    }
    const occupied: ScreenRect[] = [];

    ctx.textAlign = "center";
    ctx.textBaseline = "middle";

    for (const node of candidates) {
      const isCenter = !isGlobalOverview && node.node_id === subgraph.center_id;
      const isActive = node.node_id === activeFocusId;
      const isNeighbor = focusNeighborIds.has(node.node_id);

      if (prefs.labelMode === "hover" && !isNeighbor) {
        continue;
      }
      if (activeFocusId && prefs.labelMode === "smart" && !isNeighbor && zoom < 0.95) {
        continue;
      }

      const sx = viewWidth / 2 + panX + node.x * zoom;
      const sy = viewHeight / 2 + panY + node.y * zoom;
      if (sx < -80 || sx > viewWidth + 80 || sy < -30 || sy > viewHeight + 30) {
        continue;
      }

      const degBoost = Math.min(4.2, Math.sqrt(node.degree) * 0.85);
      const nodeScreenR = (isCenter ? 11.5 : isActive ? 9.6 : 5.8 + degBoost) * sizeScale * zoom;

      const rawLabel = node.label.length > 32 ? `${node.label.slice(0, 31)}…` : node.label;
      ctx.font =
        isCenter || isActive
          ? '650 12px -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif'
          : '500 11px -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif';

      const w = ctx.measureText(rawLabel).width + 10;
      const h = 17;
      const labelCenterY = sy - Math.max(8, nodeScreenR) - 11;
      const rect: ScreenRect = {
        x1: sx - w / 2 - 3,
        y1: labelCenterY - h / 2 - 2,
        x2: sx + w / 2 + 3,
        y2: labelCenterY + h / 2 + 2,
      };

      if (prefs.labelMode === "smart" && !isActive && !isCenter) {
        const collides = occupied.some(
          (o) => !(rect.x2 < o.x1 || rect.x1 > o.x2 || rect.y2 < o.y1 || rect.y1 > o.y2),
        );
        if (collides) continue;
      }

      occupied.push(rect);

      ctx.globalAlpha = activeFocusId && !isNeighbor ? 0.35 : 0.9;
      ctx.fillStyle = pal.bgCard;
      ctx.fillRect(sx - w / 2, labelCenterY - h / 2, w, h);

      if (isActive || isCenter) {
        ctx.strokeStyle = pal.accent;
        ctx.lineWidth = 1;
        ctx.strokeRect(sx - w / 2, labelCenterY - h / 2, w, h);
      }

      ctx.globalAlpha = activeFocusId && !isNeighbor ? 0.45 : 1;
      ctx.fillStyle = pal.ink;
      ctx.fillText(rawLabel, sx, labelCenterY + 0.5);
    }

    ctx.globalAlpha = 1;
  }

  const hoveredNode = $derived(hoveredNodeId ? simMap.get(hoveredNodeId) ?? null : null);

  $effect(() => {
    displayGraph;
    isGlobalOverview;
    motionTier;
    syncSimulationFromSubgraph();
  });

  $effect(() => {
    themeStore.activePalette;
    viewWidth;
    viewHeight;
    if (!listMode) drawCanvas();
  });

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
      <b>{displayGraph.nodes.length}</b> nodes · <b>{displayGraph.edges.length}</b> links
      {#if isGlobalOverview}
        <span class="mode-tag">FULL GRAPH</span>
      {/if}
      ·
      <span class="dot-key" style="background:var(--ark-ok)"></span> Notes ·
      <span class="dot-key" style="background:var(--ark-ink-muted)"></span> Articles ·
      <span class="dot-key" style="background:var(--ark-warn)"></span> Concepts
      {#if physicsAwake}
        <span class="live-chip ark-mono">PHYSICS</span>
      {/if}
    </span>

    <div class="bar-actions">
      <div class="label-quick" role="group" aria-label="Node Title Visibility">
        {#each [
          { id: "smart", label: "Smart Titles" },
          { id: "hover", label: "Dots Only" },
          { id: "all", label: "All Titles" },
        ] as lm}
          <button
            type="button"
            class={["lq-btn", prefs.labelMode === lm.id && "active"]}
            onclick={() => {
              prefs.labelMode = lm.id as LabelVisibilityMode;
              saveDisplayPrefs();
            }}
          >
            {lm.label}
          </button>
        {/each}
      </div>

      <div class="display-pop-wrap">
        <button
          type="button"
          class={["ark-btn", showDisplayPanel && "active-disp"]}
          onclick={() => (showDisplayPanel = !showDisplayPanel)}
        >
          <ArkIcon name="act-filter" size={13} {motionTier} />
          Display
        </button>

        {#if showDisplayPanel}
          <div class="display-popover">
            <div class="dp-head">
              <strong>Graph Visual Controls</strong>
              <button
                type="button"
                class="dp-close"
                onclick={() => (showDisplayPanel = false)}
                aria-label="Close"
              >
                <ArkIcon name="ui-close" size={13} motionTier="off" />
              </button>
            </div>

            <label class="dp-check">
              <input
                type="checkbox"
                bind:checked={prefs.collapseMirrorConcepts}
                onchange={() => {
                  lastGraphSig = "";
                  saveDisplayPrefs();
                }}
              />
              <span>Hide duplicate 1-link topic tags</span>
            </label>

            <label class="dp-check">
              <input
                type="checkbox"
                bind:checked={prefs.showOrphans}
                onchange={() => {
                  lastGraphSig = "";
                  saveDisplayPrefs();
                }}
              />
              <span>Show unlinked standalone documents</span>
            </label>

            <label class="dp-check">
              <input
                type="checkbox"
                bind:checked={prefs.showEdgeLabels}
                onchange={saveDisplayPrefs}
              />
              <span>Show relation labels on links</span>
            </label>

            <label class="dp-slider">
              <div class="dp-sl-top">
                <span>Node Size</span>
                <span class="ark-mono">{prefs.nodeSizeScale.toFixed(1)}×</span>
              </div>
              <input
                type="range"
                min="0.6"
                max="1.6"
                step="0.1"
                bind:value={prefs.nodeSizeScale}
                oninput={saveDisplayPrefs}
              />
            </label>

            <label class="dp-slider">
              <div class="dp-sl-top">
                <span>Cluster Spacing</span>
                <span class="ark-mono">{prefs.spacingScale.toFixed(1)}×</span>
              </div>
              <input
                type="range"
                min="0.6"
                max="2.0"
                step="0.1"
                bind:value={prefs.spacingScale}
                oninput={() => {
                  saveDisplayPrefs();
                  wakePhysics(0.45);
                }}
              />
            </label>

            {#if onChangeMaxNodes}
              <label class="dp-slider">
                <div class="dp-sl-top">
                  <span>Max Visible Nodes</span>
                  <span class="ark-mono">{maxNodes}</span>
                </div>
                <input
                  type="range"
                  min="40"
                  max="500"
                  step="20"
                  value={maxNodes}
                  onchange={(e) =>
                    onChangeMaxNodes(Number((e.currentTarget as HTMLInputElement).value))}
                />
              </label>
            {/if}
          </div>
        {/if}
      </div>

      <button type="button" class="ark-btn" onclick={() => (listMode = !listMode)}>
        {listMode ? "Canvas" : `Links (${displayGraph.edges.length})`}
      </button>
    </div>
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
        ondblclick={handleDoubleClick}
        onpointerdown={handlePointerDown}
        onpointermove={handlePointerMove}
        onpointerleave={() => {
          hoveredNodeId = null;
          drawCanvas();
        }}
      ></canvas>

      <div class="drag-hint">
        Click node to focus · Double-click to read · Scroll to zoom
      </div>

      <div class="hud-controls">
        <button type="button" title="Fit Entire Graph to Screen" onclick={() => fitAllNodes(true)}>
          Fit All
        </button>
        <button type="button" title="Zoom In" onclick={() => adjustZoom(1.22)}>+</button>
        <span class="ark-mono zoom-readout">{Math.round(zoom * 100)}%</span>
        <button type="button" title="Zoom Out" onclick={() => adjustZoom(0.82)}>−</button>
        <button type="button" title="Re-Layout & Fit" onclick={resetCameraAndReheat}>
          Reset
        </button>
      </div>

      {#if hoveredNode}
        <div class="node-tooltip">
          <strong>{hoveredNode.label}</strong>
          <span class="ark-mono">
            {hoveredNode.kind.replace("_", " ")}
            {#if hoveredNode.package_id}
              · {hoveredNode.package_id === "ark:pkg:user.vault"
                ? "My Vault"
                : hoveredNode.package_id.replace("ark:pkg:", "")}
            {/if}
            · {hoveredNode.degree} link{hoveredNode.degree === 1 ? "" : "s"}
          </span>
        </div>
      {/if}
    </div>
  {:else}
    <ul class="edge-list">
      {#each displayGraph.edges as edge}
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
  .mode-tag {
    font-size: 10px;
    font-weight: 700;
    letter-spacing: 0.06em;
    padding: 1px 6px;
    border-radius: 99px;
    background: color-mix(in srgb, var(--ark-accent) 15%, var(--ark-bg-card));
    color: var(--ark-ink);
  }
  .dot-key {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    display: inline-block;
    margin-left: 3px;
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
  .bar-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }
  .label-quick {
    display: inline-flex;
    gap: 2px;
    padding: 2px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
  }
  .lq-btn {
    padding: 4px 8px;
    font-size: 11.5px;
    border-radius: 4px;
    color: var(--ark-ink-muted);
  }
  .lq-btn.active {
    background: var(--ark-accent);
    color: var(--ark-accent-fg);
    font-weight: 600;
  }
  .display-pop-wrap {
    position: relative;
  }
  .active-disp {
    border-color: var(--ark-accent) !important;
  }
  .display-popover {
    position: absolute;
    right: 0;
    top: calc(100% + 6px);
    width: min(275px, calc(100vw - 28px));
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius);
    padding: 12px 13px;
    box-shadow: 0 18px 46px rgba(0, 0, 0, 0.3);
    z-index: 35;
    display: grid;
    gap: 10px;
  }
  .dp-head {
    display: flex;
    justify-content: space-between;
    align-items: center;
    font-size: 12.5px;
    border-bottom: 1px solid var(--ark-line);
    padding-bottom: 6px;
  }
  .dp-close {
    padding: 3px;
    color: var(--ark-ink-muted);
  }
  .dp-check {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
    cursor: pointer;
  }
  .dp-slider {
    display: grid;
    gap: 3px;
    font-size: 11.5px;
  }
  .dp-sl-top {
    display: flex;
    justify-content: space-between;
    color: var(--ark-ink-muted);
  }
  .canvas-stage {
    position: relative;
    width: 100%;
    height: clamp(390px, calc(100vh - 250px), 720px);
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
    background: color-mix(in srgb, var(--ark-bg-elev) 84%, transparent);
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
  }
  .hud-controls button {
    padding: 3px 8px;
    font-size: 12px;
    background: var(--ark-bg-card);
    border: 1px solid var(--ark-line);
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
    max-width: min(360px, calc(100% - 210px));
    padding: 6px 10px;
    background: color-mix(in srgb, var(--ark-bg-elev) 94%, transparent);
    border: 1px solid var(--ark-line-strong);
    border-radius: var(--ark-radius-sm);
    display: grid;
    gap: 2px;
    font-size: 12px;
    pointer-events: none;
  }
  .node-tooltip span {
    font-size: 10.5px;
    color: var(--ark-ink-muted);
  }
  .edge-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    gap: 8px;
  }
  .edge-card {
    padding: 10px 12px;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius-sm);
    display: grid;
    gap: 5px;
  }
  .edge-head {
    display: flex;
    justify-content: space-between;
    align-items: baseline;
    gap: 8px;
  }
  .edge-why {
    margin: 0;
    font-size: 12px;
    color: var(--ark-ink-muted);
  }
  .edge-actions {
    display: flex;
    gap: 6px;
  }
  @media (max-width: 640px) {
    .node-tooltip {
      top: 38px;
      bottom: auto;
      max-width: calc(100% - 24px);
    }
  }
</style>
