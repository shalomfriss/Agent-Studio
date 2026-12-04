// Interactive workflow canvas (React Flow). Drag node types from the palette,
// connect output ports to input ports to chain agents, and edit each node/edge
// in the inspector. The canvas is a view over the workflow body — every change
// is serialized back to nodes[]/edges[] (with positions) and autosaved.

import { useCallback, useEffect, useMemo, useRef, useState, DragEvent } from "react";
import {
  ReactFlow,
  ReactFlowProvider,
  Background,
  BackgroundVariant,
  Controls,
  MiniMap,
  Handle,
  Position,
  addEdge,
  useNodesState,
  useEdgesState,
  useReactFlow,
  type Node,
  type Edge,
  type Connection,
  type NodeProps,
} from "@xyflow/react";
import "@xyflow/react/dist/style.css";
import type { JsonObject, ResourceSummary, WorkflowBody, WorkflowNodeType } from "../../lib/types";
import { Field, TextInput, Select, Button } from "../ui/controls";
import { JsonEditor } from "../ui/JsonEditor";

interface StudioData extends Record<string, unknown> {
  kind: WorkflowNodeType;
  label: string;
  agent?: { id: string; version: string | null };
  config?: JsonObject;
  start?: boolean;
  finish?: boolean;
}
type StudioNode = Node<StudioData, "studio">;
interface EdgeData extends Record<string, unknown> {
  path?: string;
  port?: string;
  branch?: "true" | "false";
}
type StudioEdge = Edge<EdgeData>;

const PALETTE: { kind: WorkflowNodeType; label: string; hint: string }[] = [
  { kind: "input", label: "Input", hint: "Workflow entry" },
  { kind: "agent", label: "Agent", hint: "Run a published agent" },
  { kind: "condition", label: "Condition", hint: "Branch on a predicate" },
  { kind: "transform", label: "Transform", hint: "Map / reshape data" },
  { kind: "output", label: "Output", hint: "Workflow result" },
];

const rid = (p: string) => `${p}_${Math.random().toString(36).slice(2, 8)}`;

// ---- body <-> React Flow conversion ------------------------------------

function toFlow(body: WorkflowBody): { nodes: StudioNode[]; edges: StudioEdge[] } {
  const nodes: StudioNode[] = (body.nodes ?? []).map((n, i) => ({
    id: n.id,
    type: "studio",
    position: n.position ?? { x: 80 + (i % 3) * 220, y: 60 + Math.floor(i / 3) * 140 },
    data: { kind: n.type, label: n.label ?? n.id, agent: n.agent, config: n.config, start: n.start, finish: n.finish },
  }));
  const edges: StudioEdge[] = (body.edges ?? []).map((e) => ({
    id: e.id,
    source: e.from.nodeId,
    target: e.to.nodeId,
    sourceHandle: e.branch ?? "out",
    targetHandle: "in",
    label: e.branch,
    data: { path: e.from.path, port: e.to.port, branch: e.branch },
    animated: true,
  }));
  return { nodes, edges };
}

function toBody(base: WorkflowBody, nodes: StudioNode[], edges: StudioEdge[]): WorkflowBody {
  return {
    ...base,
    nodes: nodes.map((n) => ({
      id: n.id,
      type: n.data.kind,
      label: n.data.label,
      agent: n.data.agent,
      config: n.data.config,
      position: { x: Math.round(n.position.x), y: Math.round(n.position.y) },
      ...(n.data.start ? { start: true } : {}),
      ...(n.data.finish ? { finish: true } : {}),
    })),
    edges: edges.map((e) => ({
      id: e.id,
      from: { nodeId: e.source, path: e.data?.path || undefined },
      to: { nodeId: e.target, port: e.data?.port || undefined },
      branch: e.data?.branch,
    })),
  };
}

// ---- custom node -------------------------------------------------------

function StudioNodeView({ data, selected }: NodeProps<StudioNode>) {
  const kind = data.kind;
  const isStart = data.start || kind === "input";
  const isFinish = data.finish || kind === "output";
  return (
    <div className={`wfrf-node wfrf-node--${kind}${selected ? " is-selected" : ""}${isStart ? " is-start" : ""}${isFinish ? " is-finish" : ""}`}>
      {kind !== "input" && <Handle type="target" position={Position.Left} id="in" />}
      {(isStart || isFinish) && (
        <div className="wfrf-node__roles">
          {isStart && <span className="wfrf-role wfrf-role--start">▶ START</span>}
          {isFinish && <span className="wfrf-role wfrf-role--finish">■ FINISH</span>}
        </div>
      )}
      <div className="wfrf-node__label">{data.label}</div>
      <div className="wfrf-node__type">{kind}</div>
      {kind === "condition" ? (
        <>
          <Handle type="source" position={Position.Right} id="true" style={{ top: "32%" }} />
          <Handle type="source" position={Position.Right} id="false" style={{ top: "68%" }} />
          <span className="wfrf-node__branch wfrf-node__branch--t">T</span>
          <span className="wfrf-node__branch wfrf-node__branch--f">F</span>
        </>
      ) : (
        kind !== "output" && <Handle type="source" position={Position.Right} id="out" />
      )}
    </div>
  );
}

const nodeTypes = { studio: StudioNodeView };

// ---- canvas ------------------------------------------------------------

function Canvas({
  body,
  onChange,
  agents,
}: {
  body: WorkflowBody;
  onChange: (next: WorkflowBody) => void;
  agents: ResourceSummary[];
}) {
  const initial = useMemo(() => toFlow(body), [body.id]); // re-init only on resource switch
  const [nodes, setNodes, onNodesChange] = useNodesState<StudioNode>(initial.nodes);
  const [edges, setEdges, onEdgesChange] = useEdgesState<StudioEdge>(initial.edges);
  const [selNode, setSelNode] = useState<string | null>(null);
  const [selEdge, setSelEdge] = useState<string | null>(null);
  const { screenToFlowPosition } = useReactFlow();
  const baseRef = useRef(body);
  baseRef.current = body;

  // Debounced serialize of the authoritative RF state back to the body. Driven
  // by an effect so it always sees the latest nodes/edges (no stale closures);
  // the first run is skipped so merely opening the canvas doesn't mark a change.
  const didInit = useRef(false);
  useEffect(() => {
    if (!didInit.current) {
      didInit.current = true;
      return;
    }
    const t = window.setTimeout(() => onChange(toBody(baseRef.current, nodes, edges)), 350);
    return () => window.clearTimeout(t);
  }, [nodes, edges, onChange]);

  const onConnect = useCallback(
    (c: Connection) => {
      if (c.source === c.target) return;
      const branch = c.sourceHandle === "true" || c.sourceHandle === "false" ? (c.sourceHandle as "true" | "false") : undefined;
      setEdges((eds) => addEdge<StudioEdge>({ ...c, id: rid("edge"), label: branch, animated: true, data: { path: "", port: "", branch } }, eds));
    },
    [setEdges]
  );

  const onDrop = useCallback(
    (event: DragEvent) => {
      event.preventDefault();
      const kind = event.dataTransfer.getData("application/studio-node") as WorkflowNodeType;
      if (!kind) return;
      const position = screenToFlowPosition({ x: event.clientX, y: event.clientY });
      const config: JsonObject =
        kind === "condition" ? { expression: "score >= 0.8" } : kind === "transform" ? { mapping: {} } : {};
      setNodes((ns) => {
        const existing = new Set(ns.map((n) => n.id));
        let id: string = kind;
        let i = 1;
        while (existing.has(id)) id = `${kind}-${++i}`;
        setSelNode(id);
        setSelEdge(null);
        return [...ns, { id, type: "studio", position, data: { kind, label: id, config } } as StudioNode];
      });
    },
    [screenToFlowPosition, setNodes]
  );

  const patchNode = useCallback(
    (id: string, patch: Partial<StudioData>) => {
      setNodes((ns) => ns.map((n) => (n.id === id ? { ...n, data: { ...n.data, ...patch } } : n)));
    },
    [setNodes]
  );

  const patchEdge = useCallback(
    (id: string, patch: Partial<EdgeData>) => {
      setEdges((es) =>
        es.map((e) => (e.id === id ? { ...e, data: { ...e.data, ...patch }, label: patch.branch ?? e.data?.branch } : e))
      );
    },
    [setEdges]
  );

  // Toggle start/finish. There is a single start and a single finish, so turning
  // one on clears it on every other node.
  const setRole = useCallback(
    (id: string, role: "start" | "finish", on: boolean) => {
      setNodes((ns) =>
        ns.map((n) => {
          const mine = n.id === id;
          const value = mine ? on : on ? false : (n.data[role] as boolean | undefined);
          return { ...n, data: { ...n.data, [role]: value } };
        })
      );
    },
    [setNodes]
  );

  const deleteNode = useCallback(
    (id: string) => {
      setNodes((ns) => ns.filter((n) => n.id !== id));
      setEdges((es) => es.filter((e) => e.source !== id && e.target !== id));
      setSelNode(null);
    },
    [setNodes, setEdges]
  );

  const deleteEdge = useCallback(
    (id: string) => {
      setEdges((es) => es.filter((e) => e.id !== id));
      setSelEdge(null);
    },
    [setEdges]
  );

  const selectedNode = nodes.find((n) => n.id === selNode) ?? null;
  const selectedEdge = edges.find((e) => e.id === selEdge) ?? null;

  return (
    <div className="wfcanvas">
      <div className="wfcanvas__palette">
        <div className="wfcanvas__palette-title">Palette</div>
        {PALETTE.map((p) => (
          <div
            key={p.kind}
            className={`wfpalette-item wfpalette-item--${p.kind}`}
            draggable
            onDragStart={(e) => {
              e.dataTransfer.setData("application/studio-node", p.kind);
              e.dataTransfer.effectAllowed = "move";
            }}
            title={p.hint}
          >
            <span className="wfpalette-item__dot" />
            {p.label}
          </div>
        ))}
        <p className="wfcanvas__hint">Drag onto the canvas. Connect a node’s right port to the next node’s left port to feed its output in.</p>
      </div>

      <div className="wfcanvas__flow" onDrop={onDrop} onDragOver={(e) => { e.preventDefault(); e.dataTransfer.dropEffect = "move"; }}>
        <ReactFlow
          nodes={nodes}
          edges={edges}
          nodeTypes={nodeTypes}
          onNodesChange={onNodesChange}
          onEdgesChange={onEdgesChange}
          onConnect={onConnect}
          onNodeClick={(_, n) => { setSelNode(n.id); setSelEdge(null); }}
          onEdgeClick={(_, e) => { setSelEdge(e.id); setSelNode(null); }}
          onPaneClick={() => { setSelNode(null); setSelEdge(null); }}
          deleteKeyCode={["Backspace", "Delete"]}
          fitView
          proOptions={{ hideAttribution: true }}
        >
          <Background variant={BackgroundVariant.Dots} gap={18} size={1} />
          <Controls />
          <MiniMap pannable zoomable />
        </ReactFlow>
      </div>

      <aside className="wfcanvas__inspector">
        {selectedNode ? (
          <NodeInspector
            node={selectedNode}
            agents={agents}
            onPatch={(p) => patchNode(selectedNode.id, p)}
            onRole={(role, on) => setRole(selectedNode.id, role, on)}
            onDelete={() => deleteNode(selectedNode.id)}
          />
        ) : selectedEdge ? (
          <EdgeInspector
            edge={selectedEdge}
            nodes={nodes}
            onPatch={(p) => patchEdge(selectedEdge.id, p)}
            onDelete={() => deleteEdge(selectedEdge.id)}
          />
        ) : (
          <div className="wfcanvas__empty">
            <div className="composition__title">INSPECTOR</div>
            <p className="form__hint" style={{ margin: 0 }}>
              Select a node or edge to edit it. Drag from the palette to add nodes; drag a node’s right port to the
              next node’s left port to chain them. Mark one node <strong>START</strong> and one <strong>FINISH</strong>.
              Press <span className="mono">Delete</span> or use the buttons to remove a node or connection.
            </p>
          </div>
        )}
      </aside>
    </div>
  );
}

function NodeInspector({
  node,
  agents,
  onPatch,
  onRole,
  onDelete,
}: {
  node: StudioNode;
  agents: ResourceSummary[];
  onPatch: (p: Partial<StudioData>) => void;
  onRole: (role: "start" | "finish", on: boolean) => void;
  onDelete: () => void;
}) {
  const d = node.data;
  const isStart = d.start || d.kind === "input";
  const isFinish = d.finish || d.kind === "output";
  return (
    <div>
      <div className="composition__title">{d.kind.toUpperCase()} NODE</div>

      <div className="wfrole-toggles">
        <button
          className={`btn btn--${d.start ? "primary" : "default"}`}
          onClick={() => onRole("start", !d.start)}
          title="Execution begins here and receives the run input"
        >
          {d.start ? "✓ Start" : "Set as start"}
        </button>
        <button
          className={`btn btn--${d.finish ? "primary" : "default"}`}
          onClick={() => onRole("finish", !d.finish)}
          title="This node's output is the workflow result"
        >
          {d.finish ? "✓ Finish" : "Set as finish"}
        </button>
      </div>
      {(isStart || isFinish) && (
        <p className="form__hint" style={{ marginTop: 0 }}>
          {isStart && "Runs first; the run prompts for input here. "}
          {isFinish && "Its output is the final result."}
        </p>
      )}

      <Field label="Label">
        <TextInput value={d.label} onChange={(e) => onPatch({ label: e.target.value })} />
      </Field>
      <Field label="Node id">
        <TextInput className="input mono" value={node.id} readOnly />
      </Field>
      {d.kind === "agent" && (
        <Field label="Agent (published)" help="Only published agents can be chained.">
          <Select
            value={d.agent?.id ?? ""}
            onChange={(e) => {
              const a = agents.find((x) => x.id === e.target.value);
              onPatch({ agent: { id: e.target.value, version: a?.latestVersion ?? null } });
            }}
          >
            <option value="">— Select —</option>
            {agents.map((a) => (
              <option key={a.id} value={a.id}>{a.name} (v{a.latestVersion})</option>
            ))}
          </Select>
        </Field>
      )}
      {d.kind === "condition" && (
        <Field label="Expression" help="field OP value, e.g. score >= 0.8. The true/false ports pick the branch.">
          <TextInput className="input mono" value={String((d.config as JsonObject)?.expression ?? "")} onChange={(e) => onPatch({ config: { ...(d.config ?? {}), expression: e.target.value } })} />
        </Field>
      )}
      {d.kind === "transform" && (
        <Field label="Mapping (JSON)" help='{ "out": { "from": "/a" } } or { "out": { "literal": 1 } }'>
          <JsonEditor value={((d.config as JsonObject)?.mapping ?? {}) as any} onChange={(v) => onPatch({ config: { ...(d.config ?? {}), mapping: v as JsonObject } })} rows={6} ariaLabel="Transform mapping" />
        </Field>
      )}

      <div className="wfcanvas__delete">
        <Button variant="danger" onClick={onDelete}>
          Delete node
        </Button>
      </div>
    </div>
  );
}

function EdgeInspector({
  edge,
  nodes,
  onPatch,
  onDelete,
}: {
  edge: StudioEdge;
  nodes: StudioNode[];
  onPatch: (p: Partial<EdgeData>) => void;
  onDelete: () => void;
}) {
  const from = nodes.find((n) => n.id === edge.source);
  const to = nodes.find((n) => n.id === edge.target);
  return (
    <div>
      <div className="composition__title">CONNECTION</div>
      <p className="form__hint" style={{ marginTop: 0 }}>
        <span className="mono">{from?.data.label ?? edge.source}</span> → <span className="mono">{to?.data.label ?? edge.target}</span>
      </p>
      <Field label="From path (source output)" help="JSON Pointer into the source output, e.g. /value. Blank = merge the whole output.">
        <TextInput className="input mono" value={edge.data?.path ?? ""} placeholder="/value" onChange={(e) => onPatch({ path: e.target.value })} />
      </Field>
      <Field label="To port (target input field)" help="Target input field name. Blank = merge into the input object.">
        <TextInput className="input mono" value={edge.data?.port ?? ""} placeholder="value" onChange={(e) => onPatch({ port: e.target.value })} />
      </Field>
      {(from?.data.kind === "condition") && (
        <Field label="Branch">
          <Select value={edge.data?.branch ?? ""} onChange={(e) => onPatch({ branch: (e.target.value || undefined) as any })}>
            <option value="">—</option>
            <option value="true">true</option>
            <option value="false">false</option>
          </Select>
        </Field>
      )}
      <div className="wfcanvas__delete">
        <Button variant="danger" onClick={onDelete}>
          Delete connection
        </Button>
      </div>
    </div>
  );
}

export function WorkflowCanvas(props: { body: WorkflowBody; onChange: (next: WorkflowBody) => void; agents: ResourceSummary[] }) {
  return (
    <ReactFlowProvider>
      <Canvas {...props} />
    </ReactFlowProvider>
  );
}
