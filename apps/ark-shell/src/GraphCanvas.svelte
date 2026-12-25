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

  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let listMode = $state<boolean>(false);

  interface PositionedNode extends GraphNode {
    x: number;
    y: number;
  }

  const positioned = $derived.by<PositionedNode[]>(() => {
    const w = 880;
    const h = 380;
    const cx = w / 2;
    const cy = h / 2;
    if (subgraph.nodes.length === 0) return [];

    const others = subgraph.nodes.filter((n) => n.node_id !== subgraph.center_id);
    return subgraph.nodes.map((node) => {
      if (node.node_id === subgraph.center_id) {
        return { ...node, x: cx, y: cy };
      }
      const idx = others.findIndex((o) => o.node_id === node.node_id);
      const angle = (2 * Math.PI * Math.max(idx, 0)) / Math.max(others.length, 1);
      const ring = idx % 2 === 0 ? 120 : 158;
      return {
        ...node,
        x: cx + Math.cos(angle) * ring,
        y: cy + Math.sin(angle) * (ring * 0.84),
      };
    });
  });

  function drawCanvas() {
    if (!canvasEl) return;
    const ctx = canvasEl.getContext("2d");
    if (!ctx) return;
    const pal = themeStore.activePalette;

    ctx.clearRect(0, 0, canvasEl.width, canvasEl.height);
    const byId = new Map(positioned.map((n) => [n.node_id, n]));

    for (const edge of subgraph.edges) {
      const a = byId.get(edge.from_id);
      const b = byId.get(edge.to_id);
      if (!a || !b) continue;

      ctx.beginPath();
      if (edge.status === "candidate") {
        ctx.setLineDash([6, 4]);
        ctx.strokeStyle = pal.warn;
      } else {
        ctx.setLineDash([]);
        ctx.strokeStyle = pal.lineStrong;
      }
      ctx.lineWidth = 1.6;
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      ctx.stroke();
    }

    ctx.setLineDash([]);
    for (const node of positioned) {
      const isCenter = node.node_id === subgraph.center_id;
      ctx.beginPath();
      ctx.arc(node.x, node.y, isCenter ? 11 : 7.5, 0, Math.PI * 2);
      ctx.fillStyle = isCenter
        ? pal.accent
        : node.kind === "personal_note"
          ? pal.ok
          : node.kind === "concept"
            ? pal.warn
            : pal.inkMuted;
      ctx.fill();

      ctx.fillStyle = pal.ink;
      ctx.font = isCenter ? "600 12.5px system-ui" : "11.5px system-ui";
      ctx.textAlign = "center";
      ctx.fillText(node.label.slice(0, 30), node.x, node.y - 14);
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
      if (Math.hypot(node.x - mx, node.y - my) <= 18) {
        onSelectNode(node);
        return;
      }
    }
  }

  $effect(() => {
    positioned;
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
    </span>
    <button type="button" class="ark-btn" onclick={() => (listMode = !listMode)}>
      {listMode ? "Graph Canvas" : "Provenance & Review List"}
    </button>
  </div>

  {#if !listMode}
    <canvas
      bind:this={canvasEl}
      width="880"
      height="380"
      onclick={handleCanvasClick}
      class="graph-canvas"
    ></canvas>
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
  .graph-canvas {
    width: 100%;
    height: auto;
    background: var(--ark-bg-elev);
    border: 1px solid var(--ark-line);
    border-radius: var(--ark-radius);
    cursor: pointer;
  }
  .edge-list {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 8px;
  }
  .edge-card {
    background: var(--ark-bg-elev);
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
