// Auto-laid-out SVG DAG (spec §7). Used read-only in the editor and with live
// node statuses during a run. Nodes are ranked by longest path from the entry;
// branch edges are labelled and colored. Typed ports/labels, not color alone.

import type { WorkflowBody, WorkflowEdge, WorkflowNode } from "../lib/types";

export type NodeStatus = "pending" | "running" | "completed" | "skipped" | "failed";

const NODE_W = 150;
const NODE_H = 46;
const COL_GAP = 90;
const ROW_GAP = 26;
const PAD = 24;

export function WorkflowDiagram({
  body,
  statuses,
  onNode,
}: {
  body: WorkflowBody;
  statuses?: Record<string, NodeStatus>;
  onNode?: (nodeId: string) => void;
}) {
  const nodes = body.nodes ?? [];
  const edges = body.edges ?? [];
  if (nodes.length === 0) return <div className="reflist__empty">No nodes yet.</div>;

  const rank = computeRanks(nodes, edges);
  const byRank = new Map<number, WorkflowNode[]>();
  for (const n of nodes) {
    const r = rank.get(n.id) ?? 0;
    if (!byRank.has(r)) byRank.set(r, []);
    byRank.get(r)!.push(n);
  }
  const pos = new Map<string, { x: number; y: number }>();
  const maxRank = Math.max(...[...byRank.keys()]);
  for (const [r, list] of byRank) {
    list.forEach((n, i) => {
      pos.set(n.id, { x: PAD + r * (NODE_W + COL_GAP), y: PAD + i * (NODE_H + ROW_GAP) });
    });
  }
  const rows = Math.max(...[...byRank.values()].map((l) => l.length));
  const width = PAD * 2 + (maxRank + 1) * NODE_W + maxRank * COL_GAP;
  const height = PAD * 2 + rows * NODE_H + (rows - 1) * ROW_GAP;

  return (
    <svg className="wfdiagram" viewBox={`0 0 ${width} ${height}`} role="img" aria-label="Workflow graph">
      <defs>
        <marker id="arrow" markerWidth="8" markerHeight="8" refX="7" refY="4" orient="auto">
          <path d="M0,0 L8,4 L0,8 Z" fill="var(--color-border)" />
        </marker>
      </defs>
      {edges.map((e) => (
        <EdgeLine key={e.id} edge={e} pos={pos} />
      ))}
      {nodes.map((n) => {
        const p = pos.get(n.id)!;
        const st = statuses?.[n.id] ?? "pending";
        return (
          <g
            key={n.id}
            transform={`translate(${p.x},${p.y})`}
            className={`wfnode wfnode--${st}${onNode ? " wfnode--click" : ""}`}
            onClick={() => onNode?.(n.id)}
          >
            <rect width={NODE_W} height={NODE_H} rx={7} />
            <text x={10} y={19} className="wfnode__label">
              {n.label || n.id}
            </text>
            <text x={10} y={35} className="wfnode__type">
              {n.type}
            </text>
          </g>
        );
      })}
    </svg>
  );
}

function EdgeLine({ edge, pos }: { edge: WorkflowEdge; pos: Map<string, { x: number; y: number }> }) {
  const from = pos.get(edge.from.nodeId);
  const to = pos.get(edge.to.nodeId);
  if (!from || !to) return null;
  const x1 = from.x + NODE_W;
  const y1 = from.y + NODE_H / 2;
  const x2 = to.x;
  const y2 = to.y + NODE_H / 2;
  const midX = (x1 + x2) / 2;
  const d = `M ${x1} ${y1} C ${midX} ${y1}, ${midX} ${y2}, ${x2} ${y2}`;
  const cls = edge.branch === "true" ? "wfedge--true" : edge.branch === "false" ? "wfedge--false" : "";
  return (
    <g className={`wfedge ${cls}`}>
      <path d={d} markerEnd="url(#arrow)" fill="none" />
      {edge.branch && (
        <text x={midX} y={(y1 + y2) / 2 - 4} className="wfedge__label">
          {edge.branch}
        </text>
      )}
    </g>
  );
}

/** Longest-path rank from entry nodes (nodes with no incoming edges). */
function computeRanks(nodes: WorkflowNode[], edges: WorkflowEdge[]): Map<string, number> {
  const rank = new Map<string, number>();
  const incoming = new Map<string, number>();
  nodes.forEach((n) => incoming.set(n.id, 0));
  edges.forEach((e) => incoming.set(e.to.nodeId, (incoming.get(e.to.nodeId) ?? 0) + 1));

  const queue = nodes.filter((n) => (incoming.get(n.id) ?? 0) === 0).map((n) => n.id);
  queue.forEach((id) => rank.set(id, 0));
  const indeg = new Map(incoming);
  let i = 0;
  while (i < queue.length) {
    const id = queue[i++];
    const r = rank.get(id) ?? 0;
    for (const e of edges.filter((e) => e.from.nodeId === id)) {
      rank.set(e.to.nodeId, Math.max(rank.get(e.to.nodeId) ?? 0, r + 1));
      const d = (indeg.get(e.to.nodeId) ?? 1) - 1;
      indeg.set(e.to.nodeId, d);
      if (d === 0) queue.push(e.to.nodeId);
    }
  }
  nodes.forEach((n) => {
    if (!rank.has(n.id)) rank.set(n.id, 0);
  });
  return rank;
}
