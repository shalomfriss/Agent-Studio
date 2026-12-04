// Visual workflow designer (spec §7). Compose agents and control-flow nodes as a
// directed graph. This editor pairs an accessible node/edge list (the spec's
// required list-based alternative) with a live auto-laid-out diagram.

import { useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { Suspense, lazy } from "react";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { Field, TextInput, Select, Button } from "../components/ui/controls";
import { JsonEditor } from "../components/ui/JsonEditor";
import { useDraft } from "../lib/useDraft";

// React Flow is heavy — load it only when the canvas is opened.
const WorkflowCanvas = lazy(() =>
  import("../components/workflow/WorkflowCanvas").then((m) => ({ default: m.WorkflowCanvas }))
);
import { api, toAppError } from "../lib/api";
import type { Issue, JsonObject, WorkflowBody, WorkflowEdge, WorkflowNode, WorkflowNodeType } from "../lib/types";
import { usePublished } from "./editorUtils";

const SECTIONS: SectionDef[] = [
  { id: "canvas", label: "Canvas", paths: ["/nodes", "/edges"] },
  { id: "general", label: "General", paths: ["/name", "/slug", "/description", "/inputSchema", "/outputSchema", "/maxConcurrency"] },
  { id: "nodes", label: "Nodes (list)", paths: ["/nodes"] },
  { id: "edges", label: "Edges (list)", paths: ["/edges"] },
];

export function WorkflowEditor() {
  const { id } = useParams();
  const navigate = useNavigate();
  const ctrl = useDraft(id);
  const [active, setActive] = useState("canvas");
  const agents = usePublished("agent");
  const body = ctrl.body as unknown as WorkflowBody;
  const set = (patch: Partial<WorkflowBody>) => ctrl.setBody({ ...(ctrl.body as any), ...patch });

  async function onTest() {
    await ctrl.saveNow();
    if (id) navigate(`/workflow-run/${id}`);
  }

  return (
    <EditorShell
      ctrl={ctrl}
      kindLabel="Workflow"
      sections={SECTIONS}
      active={active}
      onActive={setActive}
      backTo="/workflows"
      onTest={onTest}
      fullBleed={active === "canvas"}
      inspector={<Inspector id={id} body={body} />}
    >
      {active === "canvas" && !ctrl.loading && (
        <Suspense fallback={<div className="editor__loading">Loading canvas…</div>}>
          <WorkflowCanvas body={body} onChange={(b) => ctrl.setBody(b as any)} agents={agents} />
        </Suspense>
      )}
      {active === "general" && <General body={body} set={set} />}
      {active === "nodes" && <Nodes body={body} set={set} />}
      {active === "edges" && <Edges body={body} set={set} />}
    </EditorShell>
  );
}

type SetFn = (patch: Partial<WorkflowBody>) => void;

function General({ body, set }: { body: WorkflowBody; set: SetFn }) {
  return (
    <div className="form">
      <h2 className="form__title">General</h2>
      <Field label="Name" required>
        <TextInput value={body.name ?? ""} onChange={(e) => set({ name: e.target.value })} />
      </Field>
      <Field label="Description">
        <TextInput value={body.description ?? ""} onChange={(e) => set({ description: e.target.value })} />
      </Field>
      <Field label="Max concurrency" help="Upper bound on ready nodes run in parallel.">
        <TextInput type="number" min="1" value={body.maxConcurrency ?? 4} onChange={(e) => set({ maxConcurrency: Number(e.target.value) })} />
      </Field>
      <Field label="Workflow input schema (JSON Schema 2020-12)">
        <JsonEditor value={body.inputSchema as any} onChange={(v) => set({ inputSchema: v as JsonObject })} ariaLabel="Workflow input schema" />
      </Field>
      <Field label="Workflow output schema (JSON Schema 2020-12)">
        <JsonEditor value={body.outputSchema as any} onChange={(v) => set({ outputSchema: v as JsonObject })} ariaLabel="Workflow output schema" />
      </Field>
    </div>
  );
}

function Nodes({ body, set }: { body: WorkflowBody; set: SetFn }) {
  const agents = usePublished("agent");
  const nodes = body.nodes ?? [];
  const [newType, setNewType] = useState<WorkflowNodeType>("agent");

  function addNode() {
    const base = newType;
    let n = 1;
    let nid = `${base}-${n}`;
    while (nodes.some((x) => x.id === nid)) nid = `${base}-${++n}`;
    const node: WorkflowNode = { id: nid, type: newType, label: nid };
    if (newType === "condition") node.config = { expression: "score >= 0.8" };
    if (newType === "transform") node.config = { mapping: {} };
    set({ nodes: [...nodes, node] });
  }

  function update(i: number, patch: Partial<WorkflowNode>) {
    const next = [...nodes];
    next[i] = { ...next[i], ...patch };
    set({ nodes: next });
  }

  return (
    <div className="form">
      <h2 className="form__title">Nodes</h2>
      <div className="refadder">
        <Select value={newType} onChange={(e) => setNewType(e.target.value as WorkflowNodeType)}>
          <option value="agent">Agent</option>
          <option value="condition">Condition</option>
          <option value="transform">Transform</option>
          <option value="input">Input</option>
          <option value="output">Output</option>
        </Select>
        <Button onClick={addNode}>Add node</Button>
      </div>

      <div className="reflist">
        {nodes.map((node, i) => (
          <div key={node.id} className="refrow refrow--tall">
            <div className="refrow__main">
              <span className="refrow__name">
                <span className="mono">{node.id}</span> · {node.type}
              </span>
            </div>
            <Field label="Label">
              <TextInput value={node.label ?? ""} onChange={(e) => update(i, { label: e.target.value })} />
            </Field>
            {node.type === "agent" && (
              <Field label="Agent (published)">
                <Select
                  value={node.agent?.id ?? ""}
                  onChange={(e) => {
                    const a = agents.find((x) => x.id === e.target.value);
                    update(i, { agent: { id: e.target.value, version: a?.latestVersion ?? null } });
                  }}
                >
                  <option value="">— Select —</option>
                  {agents.map((a) => (
                    <option key={a.id} value={a.id}>
                      {a.name} (v{a.latestVersion})
                    </option>
                  ))}
                </Select>
              </Field>
            )}
            {node.type === "condition" && (
              <Field label="Expression" help="e.g. score >= 0.8 (field OP value)">
                <TextInput
                  className="input mono"
                  value={String((node.config as JsonObject)?.expression ?? "")}
                  onChange={(e) => update(i, { config: { ...(node.config ?? {}), expression: e.target.value } })}
                />
              </Field>
            )}
            {node.type === "transform" && (
              <Field label="Mapping (JSON)" help='e.g. { "out": { "from": "/a" } } or { "out": { "literal": 1 } }'>
                <JsonEditor
                  value={((node.config as JsonObject)?.mapping ?? {}) as any}
                  onChange={(v) => update(i, { config: { ...(node.config ?? {}), mapping: v as JsonObject } })}
                  rows={5}
                  ariaLabel={`Mapping for ${node.id}`}
                />
              </Field>
            )}
            <button className="link link--danger" onClick={() => set({ nodes: nodes.filter((_, j) => j !== i) })}>
              Remove
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}

function Edges({ body, set }: { body: WorkflowBody; set: SetFn }) {
  const nodes = body.nodes ?? [];
  const edges = body.edges ?? [];

  function addEdge() {
    let n = 1;
    let eid = `e${n}`;
    while (edges.some((x) => x.id === eid)) eid = `e${++n}`;
    const from = nodes[0]?.id ?? "";
    const to = nodes[1]?.id ?? "";
    set({ edges: [...edges, { id: eid, from: { nodeId: from }, to: { nodeId: to } }] });
  }

  function update(i: number, edge: WorkflowEdge) {
    const next = [...edges];
    next[i] = edge;
    set({ edges: next });
  }

  return (
    <div className="form">
      <h2 className="form__title">Edges</h2>
      <p className="form__hint">Each edge maps a source output path to a target input port. Edges from a condition must be labelled true/false.</p>
      <Button onClick={addEdge}>Add edge</Button>

      <div className="reflist">
        {edges.map((edge, i) => {
          const fromNode = nodes.find((n) => n.id === edge.from.nodeId);
          const isCond = fromNode?.type === "condition";
          return (
            <div key={edge.id} className="refrow refrow--tall">
              <div className="refrow__main">
                <span className="refrow__name mono">{edge.id}</span>
              </div>
              <Field label="From node">
                <Select value={edge.from.nodeId} onChange={(e) => update(i, { ...edge, from: { ...edge.from, nodeId: e.target.value } })}>
                  {nodes.map((n) => (
                    <option key={n.id} value={n.id}>{n.id}</option>
                  ))}
                </Select>
              </Field>
              <Field label="From path" help="JSON Pointer into source output, e.g. /value">
                <TextInput className="input mono" value={edge.from.path ?? ""} onChange={(e) => update(i, { ...edge, from: { ...edge.from, path: e.target.value } })} />
              </Field>
              <Field label="To node">
                <Select value={edge.to.nodeId} onChange={(e) => update(i, { ...edge, to: { ...edge.to, nodeId: e.target.value } })}>
                  {nodes.map((n) => (
                    <option key={n.id} value={n.id}>{n.id}</option>
                  ))}
                </Select>
              </Field>
              <Field label="To port" help="Target input field">
                <TextInput className="input mono" value={edge.to.port ?? ""} onChange={(e) => update(i, { ...edge, to: { ...edge.to, port: e.target.value } })} />
              </Field>
              {isCond && (
                <Field label="Branch">
                  <Select value={edge.branch ?? ""} onChange={(e) => update(i, { ...edge, branch: (e.target.value || undefined) as any })}>
                    <option value="">—</option>
                    <option value="true">true</option>
                    <option value="false">false</option>
                  </Select>
                </Field>
              )}
              <button className="link link--danger" onClick={() => set({ edges: edges.filter((_, j) => j !== i) })}>
                Remove
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}

function Inspector({ id, body }: { id: string | undefined; body: WorkflowBody }) {
  const [issues, setIssues] = useState<Issue[] | null>(null);
  const [checking, setChecking] = useState(false);

  async function validate() {
    if (!id) return;
    setChecking(true);
    try {
      const r = await api.validateWorkflow(id);
      setIssues(r.issues);
    } catch (e) {
      setIssues([{ path: "/", message: toAppError(e).message, severity: "error" }]);
    } finally {
      setChecking(false);
    }
  }

  return (
    <div className="composition">
      <h3 className="composition__title">WORKFLOW</h3>
      <div className="composition__row">
        <span className="composition__key">Nodes</span>
        <span className="composition__val">{body.nodes?.length ?? 0}</span>
      </div>
      <div className="composition__row">
        <span className="composition__key">Edges</span>
        <span className="composition__val">{body.edges?.length ?? 0}</span>
      </div>
      <Button onClick={validate} disabled={checking}>
        {checking ? "Validating…" : "Validate graph"}
      </Button>
      {issues && (
        <div className="wfissues">
          {issues.length === 0 ? (
            <p className="savestatus--ok">Graph is valid.</p>
          ) : (
            issues.map((is, i) => (
              <div key={i} className={`wfissue wfissue--${is.severity}`}>
                <span className="mono">{is.path}</span> {is.message}
              </div>
            ))
          )}
        </div>
      )}
    </div>
  );
}
