// Workflow run playground (spec §7 run controls): launch with input JSON, watch
// node statuses on the live diagram, open per-node child traces.

import { useEffect, useMemo, useRef, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { api, onAnyRunEvent, toAppError } from "../lib/api";
import type { DraftResource, JsonObject, JsonValue, RunEventDto, WorkflowBody } from "../lib/types";
import { useRun } from "../lib/useRun";
import { WorkflowDiagram, NodeStatus } from "../components/WorkflowDiagram";
import { JsonEditor } from "../components/ui/JsonEditor";
import { FileDropzone } from "../components/ui/FileDropzone";
import { Badge, Button, Field, TextArea } from "../components/ui/controls";
import { StringList } from "./editorUtils";
import { useToast } from "../lib/toast";

interface InputFile {
  artifactId: string;
  name: string;
  mimeType: string;
  size: number;
}

export function WorkflowPlayground() {
  const { id } = useParams();
  const navigate = useNavigate();
  const toast = useToast();
  const [wf, setWf] = useState<DraftResource | null>(null);
  const [mode, setMode] = useState<"form" | "json">("form");
  const [text, setText] = useState("");
  const [files, setFiles] = useState<InputFile[]>([]);
  const [urls, setUrls] = useState<string[]>([]);
  const [uploading, setUploading] = useState(false);
  const [rawJson, setRawJson] = useState<JsonValue>({});
  const [runId, setRunId] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const ctrl = useRun(runId);

  // Live child agent-run events, bucketed by child runId (deduped by seq), so we
  // can show each node's full trace inline — including the LLM's output.
  const [childEvents, setChildEvents] = useState<Record<string, RunEventDto[]>>({});
  const childSeen = useRef<Set<string>>(new Set());
  useEffect(() => {
    if (!runId) return;
    setChildEvents({});
    childSeen.current = new Set();
    let unlisten: (() => void) | null = null;
    onAnyRunEvent((rid, ev) => {
      // The workflow run itself is handled by useRun; collect child runs here.
      if (rid === runId) return;
      const key = `${rid}:${ev.seq}`;
      if (childSeen.current.has(key)) return;
      childSeen.current.add(key);
      setChildEvents((prev) => {
        const list = prev[rid] ? [...prev[rid], ev] : [ev];
        list.sort((a, b) => a.seq - b.seq);
        return { ...prev, [rid]: list };
      });
    }).then((u) => (unlisten = u));
    return () => {
      if (unlisten) unlisten();
    };
  }, [runId]);

  useEffect(() => {
    if (!id) return;
    api
      .getResource(id)
      .then((w) => {
        setWf(w);
        setRawJson(sampleFromSchema((w.body as any).inputSchema ?? {}));
      })
      .catch((e) => toast.error(toAppError(e).message));
  }, [id, toast]);

  // The run input: either the structured form (text/files/urls) or raw JSON.
  function buildInput(): JsonValue {
    if (mode === "json") return rawJson;
    const o: JsonObject = {};
    if (text.trim()) o.text = text;
    if (files.length) o.files = files as unknown as JsonValue;
    if (urls.length) o.urls = urls;
    return o;
  }

  async function onFiles(dropped: File[]) {
    setUploading(true);
    try {
      const added: InputFile[] = [];
      for (const f of dropped) {
        const buf = new Uint8Array(await f.arrayBuffer());
        const meta = await api.createArtifact(f.name, f.type || "application/octet-stream", buf);
        added.push({ artifactId: meta.id, name: meta.name, mimeType: meta.mimeType, size: meta.size });
      }
      setFiles((prev) => [...prev, ...added]);
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setUploading(false);
    }
  }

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
      const { runId: newId } = await api.startWorkflow(id, buildInput());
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
          <div className="playground__inputhead">
            <h3 className="runview__h" style={{ margin: 0 }}>Run input</h3>
            <button
              className="link"
              onClick={() => {
                if (mode === "form") setRawJson(buildInput());
                setMode(mode === "form" ? "json" : "form");
              }}
            >
              {mode === "form" ? "Raw JSON" : "Form"}
            </button>
          </div>
          <p className="form__hint" style={{ marginTop: 0 }}>
            Fed to the <strong>start</strong> node, then chained node to node.
          </p>

          {mode === "form" ? (
            <>
              <Field label="Text">
                <TextArea rows={5} value={text} placeholder="Describe the task or paste content…" onChange={(e) => setText(e.target.value)} />
              </Field>
              <Field label="Files">
                <FileDropzone onFiles={onFiles} disabled={uploading} hint="Attach files to pass to the run" />
                {files.length > 0 && (
                  <div className="reflist" style={{ marginTop: "var(--sp-2)" }}>
                    {files.map((f, i) => (
                      <div key={f.artifactId} className="refrow">
                        <span className="refrow__name mono">{f.name}</span>
                        <button className="link link--danger" onClick={() => setFiles(files.filter((_, j) => j !== i))}>
                          Remove
                        </button>
                      </div>
                    ))}
                  </div>
                )}
              </Field>
              <Field label="URLs">
                <StringList values={urls} onChange={setUrls} placeholder="https://…" ariaLabel="Add URL" />
              </Field>
            </>
          ) : (
            <JsonEditor value={rawJson} onChange={setRawJson} rows={10} ariaLabel="Workflow input JSON" />
          )}

          <Button variant="primary" onClick={run} disabled={starting || uploading}>
            {starting ? "Starting…" : "Run workflow"}
          </Button>
        </section>

        <section className="playground__run">
          {body && (
            <div className="wfdiagram__wrap">
              <WorkflowDiagram body={body} statuses={statuses} onNode={openNode} />
            </div>
          )}
          {runId && ctrl.detail && ctrl.detail.error != null && (
            <div className="runfail" role="alert">
              <strong>Run failed:</strong> {errText(ctrl.detail.error)}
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
                    const childId = p.childRunId ? String(p.childRunId) : undefined;
                    const child = childId ? childEvents[childId] ?? [] : [];
                    return (
                      <li key={ev.seq} className="trace__item">
                        <span className={`trace__dot trace__dot--${dotFor(ev.kind)}`} />
                        <div className="trace__body">
                          <span className="trace__title">{ev.kind.replace(".", " ")}</span>{" "}
                          <span className="trace__detail">
                            {String(p.nodeId ?? p.status ?? "")}
                            {p.error ? ` — ${errText(p.error)}` : ""}
                          </span>
                          {/* Inline the child agent run's detailed trace (incl. LLM output). */}
                          {ev.kind === "node.started" && child.length > 0 && (
                            <ul className="subtrace">
                              {child.map((ce) => {
                                const d = describeChild(ce);
                                if (!d) return null;
                                return (
                                  <li key={ce.seq} className="subtrace__item">
                                    <span className="subtrace__kind">{d.label}</span>
                                    {d.text && <span className="subtrace__text">{d.text}</span>}
                                  </li>
                                );
                              })}
                              {childId && (
                                <li className="subtrace__item">
                                  <button className="link" onClick={() => navigate(`/executions/${childId}`)}>
                                    Open full trace →
                                  </button>
                                </li>
                              )}
                            </ul>
                          )}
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

// Turn a child agent-run event into a readable trace line. Surfaces the LLM's
// output text ("what the llm is thinking") plus tool calls and evaluations.
function describeChild(ev: RunEventDto): { label: string; text?: string } | null {
  const p = ev.payload as JsonObject;
  switch (ev.kind) {
    case "context.assembled":
      return { label: "context", text: `${(p.skills as unknown[])?.length ?? 0} skill(s), ${p.knowledgeChunks ?? 0} knowledge chunk(s)` };
    case "model.request":
      return { label: "model →", text: p.repairing ? "repair attempt" : "thinking…" };
    case "model.delta":
      return { label: "", text: String(p.text ?? "") };
    case "model.completed":
      return { label: "model ✦", text: String(p.text ?? "response") };
    case "tool.requested":
      return { label: "tool →", text: `${p.toolId ?? ""} ${JSON.stringify(p.args ?? {})}` };
    case "tool.completed":
      return p.error
        ? { label: "tool ✗", text: errText(p.error) }
        : { label: "tool ✓", text: `${p.toolId ?? ""} (${p.ms ?? 0} ms)` };
    case "eval.completed":
      return { label: p.pass ? "eval ✓" : "eval ✗", text: `${p.evaluator ?? ""}${p.feedback ? `: ${p.feedback}` : ""}` };
    case "run.status":
      return { label: "result", text: String(p.status ?? "") };
    default:
      return null;
  }
}

function errText(err: unknown): string {
  if (err && typeof err === "object") {
    const o = err as Record<string, unknown>;
    if (typeof o.message === "string") return o.message;
  }
  return String(err);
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
