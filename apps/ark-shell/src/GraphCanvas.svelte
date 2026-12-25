<script lang="ts">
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

  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let listMode = $state<boolean>(false);
  let selectedEdge = $state<GraphEdge | null>(null);

  interface PositionedNode extends GraphNode {
    x: number;
    y: number;
  }

  let positioned = $derived.by<PositionedNode[]>(() => {
    const w = 860;
    const h = 340;
    const cx = w / 2;
    const cy = h / 2;
    const total = subgraph.nodes.length;
    if (total === 0) return [];

    const others = subgraph.nodes.filter((n) => n.node_id !== subgraph.center_id);
    return subgraph.nodes.map((node) => {
      if (node.node_id === subgraph.center_id) {
        return { ...node, x: cx, y: cy };
      }
      const idx = others.findIndex((o) => o.node_id === node.node_id);
      const angle = (2 * Math.PI * Math.max(idx, 0)) / Math.max(others.length, 1);
      const ring = idx % 2 === 0 ? 115 : 145;
      return {
        ...node,
        x: cx + Math.cos(angle) * ring,
        y: cy + Math.sin(angle) * (ring * 0.82),
      };
    });
  });

  function drawCanvas() {
    if (!canvasEl) return;
    const ctx = canvasEl.getContext("2d");
    if (!ctx) return;

    ctx.clearRect(0, 0, canvasEl.width, canvasEl.height);
    const byId = new Map(positioned.map((n) => [n.node_id, n]));

    for (const edge of subgraph.edges) {
      const a = byId.get(edge.from_id);
      const b = byId.get(edge.to_id);
      if (!a || !b) continue;

      ctx.beginPath();
      if (edge.status === "candidate") {
        ctx.setLineDash([5, 4]);
        ctx.strokeStyle = "#d29922";
      } else {
        ctx.setLineDash([]);
        ctx.strokeStyle = "#4b5568";
      }
      ctx.lineWidth = selectedEdge === edge ? 2.4 : 1.4;
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }

    ctx.setLineDash([]);
    for (const node of positioned) {
      const isCenter = node.node_id === subgraph.center_id;
      ctx.beginPath();
      ctx.arc(node.x, node.y, isCenter ? 10 : 7, 0, Math.PI * 2);
      ctx.fillStyle =
        node.kind === "concept"
          ? "#a371f7"
          : node.kind === "personal_note"
            ? "#3fb950"
            : "#58a6ff";
      ctx.fill();

      ctx.fillStyle = "#e6e9ef";
      ctx.font = isCenter ? "600 12px system-ui" : "11px system-ui";
      ctx.textAlign = "center";
      ctx.fillText(node.label.slice(0, 28), node.x, node.y - 13);
    }
  }

  function handleCanvasClick(event: MouseEvent) {
    if (!canvasEl) return;
    const rect = canvasEl.getBoundingClientRect();
    const scaleX = canvasEl.width / rect.width;
    const scaleY = canvasEl.height / rect.height;
    const mx = (event.clientX - rect.left) * scaleX;
    const my = (event.clientY - rect.top) * scaleY;

    for (const node of positioned) {
      const dist = Math.hypot(node.x - mx, node.y - my);
      if (dist <= 16) {
        onSelectNode(node);
        return;
      }
    }
  }

  $effect(() => {
    positioned;
    selectedEdge;
    if (!listMode) drawCanvas();
  });
</script>

<div style="display: grid; gap: 0.6rem;">
  <div style="display: flex; justify-content: space-between; align-items: center; font-size: 0.84rem;">
    <span>
      Nodes: {subgraph.nodes.length} · Edges: {subgraph.edges.length}
      {#if subgraph.truncated}(Bounded limit reached){/if}
      · <span style="color: #4b5568;">━━ Explicit</span>
      · <span style="color: #d29922;">╌╌ Inferred Candidate</span>
    </span>
    <button
      type="button"
      onclick={() => (listMode = !listMode)}
      style="padding: 0.25rem 0.65rem; border-radius: 4px; border: 1px solid #303642; background: transparent; color: inherit; cursor: pointer;"
    >
      {listMode ? "Canvas View" : "Accessible List & Provenance View"}
    </button>
  </div>

  {#if !listMode}
    <canvas
      bind:this={canvasEl}
      width="860"
      height="340"
      onclick={handleCanvasClick}
      style="width: 100%; height: auto; background: #10131a; border: 1px solid #222834; border-radius: 6px; cursor: pointer;"
    ></canvas>
  {:else}
    <ul style="list-style: none; display: grid; gap: 0.45rem; font-size: 0.84rem;">
      {#each subgraph.edges as edge}
        <li style="border: 1px solid #232936; border-radius: 6px; padding: 0.6rem; display: grid; gap: 0.25rem;">
          <div>
            <strong>{edge.relation}</strong> ·
            <code>{edge.origin}</code> ·
            <span style="color: {edge.status === 'candidate' ? '#d29922' : '#3fb950'};">{edge.status}</span>
            {#if edge.confidence !== null}
              (confidence {(edge.confidence * 100).toFixed(0)}%)
            {/if}
          </div>
          <div style="opacity: 0.85;">Why connected: {edge.explanation}</div>
          {#if edge.status === "candidate" && edge.edge_id !== null}
            <div style="display: flex; gap: 0.4rem; margin-top: 0.2rem;">
              <button
                type="button"
                onclick={() => onReviewEdge(edge.edge_id!, true)}
                style="padding: 0.2rem 0.55rem; border-radius: 4px; border: 1px solid #2ea043; background: transparent; color: #3fb950; cursor: pointer;"
              >
                Confirm Connection
              </button>
              <button
                type="button"
                onclick={() => onReviewEdge(edge.edge_id!, false)}
                style="padding: 0.2rem 0.55rem; border-radius: 4px; border: 1px solid #f85149; background: transparent; color: #ff7b72; cursor: pointer;"
              >
                Dismiss
              </button>
            </div>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>
