// Workflow run playground (spec §7 run controls): launch with input JSON, watch
// node statuses on the live diagram, open per-node child traces.

import { useEffect, useMemo, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { api, toAppError } from "../lib/api";
import type { DraftResource, JsonObject, JsonValue, WorkflowBody } from "../lib/types";
import { useRun } from "../lib/useRun";
import { WorkflowDiagram, NodeStatus } from "../components/WorkflowDiagram";
import { JsonEditor } from "../components/ui/JsonEditor";
import { Badge, Button } from "../components/ui/controls";
import { useToast } from "../lib/toast";

export function WorkflowPlayground() {
  const { id } = useParams();
  const navigate = useNavigate();
  const toast = useToast();
  const [wf, setWf] = useState<DraftResource | null>(null);
  const [input, setInput] = useState<JsonValue>({});
  const [runId, setRunId] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const ctrl = useRun(runId);

  useEffect(() => {
    if (!id) return;
    api
      .getResource(id)
      .then((w) => {
        setWf(w);
        setInput(sampleFromSchema((w.body as any).inputSchema ?? {}));
      })
      .catch((e) => toast.error(toAppError(e).message));
  }, [id, toast]);

  const body = wf?.body as unknown as WorkflowBody | undefined;

  // Derive per-node status + child-run links from the event stream.
  const { statuses, childRuns } = useMemo(() => {
    const statuses: Record<string, NodeStatus> = {};
    const childRuns: Record<string, string> = {};
    for (const ev of ctrl.events) {
      const p = ev.payload as JsonObject;
      const nid = String(p.nodeId ?? "");
      if (!nid) continue;
      if (ev.kind === "node.started") statuses[nid] = "running";
      if (ev.kind === "node.completed") statuses[nid] = "completed";
      if (ev.kind === "node.skipped") statuses[nid] = "skipped";
      if (ev.kind === "node.failed") statuses[nid] = "failed";
      if (p.childRunId) childRuns[nid] = String(p.childRunId);
    }
    return { statuses, childRuns };
  }, [ctrl.events]);

  const title = (body?.name as string) || "Workflow";

  async function run() {
    if (!id) return;
    setStarting(true);
    try {
      const { runId: newId } = await api.startWorkflow(id, input);
      setRunId(newId);
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setStarting(false);
    }
  }

  function openNode(nodeId: string) {
    const child = childRuns[nodeId];
    if (child) navigate(`/executions/${child}`);
  }

  return (
    <div className="editor">
      <div className="editor__header">
        <div className="editor__titleblock">
          <button className="editor__back" onClick={() => navigate(`/workflows/${id}`)} aria-label="Back to editor">
            ←
          </button>
          <div>
            <h1 className="editor__title">Run · {title}</h1>
            <div className="editor__subtitle">
              <span className="editor__kind">Workflow run</span>
              {wf?.hasDraft && <span className="badge badge--warning">Ephemeral draft snapshot</span>}
              {ctrl.detail && <Badge tone={toneFor(ctrl.detail.status)}>{label(ctrl.detail.status)}</Badge>}
            </div>
          </div>
        </div>
        <div className="editor__actions">
          {ctrl.detail && !ctrl.isTerminal && (
            <Button variant="danger" onClick={() => void ctrl.cancel()}>
              Cancel
            </Button>
          )}
        </div>
      </div>

      <div className="editor__body">
        <section className="playground__input">
          <h3 className="runview__h">Input · JSON</h3>
          <JsonEditor value={input} onChange={setInput} rows={8} ariaLabel="Workflow input JSON" />
          <Button variant="primary" onClick={run} disabled={starting}>
            {starting ? "Starting…" : "Run workflow"}
          </Button>
        </section>

        <section className="playground__run">
          {body && (
            <div className="wfdiagram__wrap">
              <WorkflowDiagram body={body} statuses={statuses} onNode={openNode} />
            </div>
          )}
          {runId && (
            <>
              <h3 className="runview__h">Node trace</h3>
              <ol className="trace">
                {ctrl.events
                  .filter((e) => e.kind.startsWith("node.") || e.kind.startsWith("workflow."))
                  .map((ev) => {
                    const p = ev.payload as JsonObject;
                    return (
                      <li key={ev.seq} className="trace__item">
                        <span className={`trace__dot trace__dot--${dotFor(ev.kind)}`} />
                        <div className="trace__body">
                          <span className="trace__title">{ev.kind.replace(".", " ")}</span>{" "}
                          <span className="trace__detail">
                            {String(p.nodeId ?? p.status ?? "")}
                            {p.childRunId ? " · open trace →" : ""}
                          </span>
                        </div>
                      </li>
                    );
                  })}
              </ol>
              {ctrl.detail?.output != null && (
                <div className="outputblock">
                  <h3 className="runview__h">Output · JSON</h3>
                  <pre className="codeblock mono">{JSON.stringify(ctrl.detail.output, null, 2)}</pre>
                </div>
              )}
              {ctrl.detail?.error != null && (
                <div className="outputblock">
                  <h3 className="runview__h">Terminal error</h3>
                  <pre className="codeblock codeblock--error mono">{JSON.stringify(ctrl.detail.error, null, 2)}</pre>
                </div>
              )}
            </>
          )}
        </section>
      </div>
    </div>
  );
}

function dotFor(kind: string): string {
  if (kind === "node.completed" || kind === "workflow.status") return "success";
  if (kind === "node.failed") return "danger";
  if (kind === "node.skipped") return "warning";
  return "accent";
}
function toneFor(s: string): "success" | "accent" | "warning" | "danger" {
  if (s === "succeeded") return "success";
  if (s === "running" || s === "queued") return "accent";
  if (s === "timed_out" || s === "canceled") return "warning";
  return "danger";
}
function label(s: string): string {
  return s.replace("_", " ").replace(/\b\w/g, (c) => c.toUpperCase());
}

function sampleFromSchema(schema: JsonValue): JsonValue {
  if (!schema || typeof schema !== "object" || Array.isArray(schema)) return {};
  const s = schema as JsonObject;
  switch (s.type) {
    case "object": {
      const out: JsonObject = {};
      const props = (s.properties as JsonObject) ?? {};
      const required = (s.required as string[]) ?? Object.keys(props);
      for (const key of required) if (props[key]) out[key] = sampleFromSchema(props[key]);
      return out;
    }
    case "array":
      return s.items ? [sampleFromSchema(s.items)] : [];
    case "string":
      return "text";
    case "number":
    case "integer":
      return 0;
    case "boolean":
      return false;
    default:
      return "";
  }
}
