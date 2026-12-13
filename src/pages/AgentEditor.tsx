// Agent builder (spec §3/§4). Canonical AgentDefinition edited through sectioned
// forms with a live composition inspector. Declarative editing, not chat-driven.

import { useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { ExportPanel } from "../components/ExportPanel";
import { Field, TextInput, TextArea, Select, Button } from "../components/ui/controls";
import { JsonEditor } from "../components/ui/JsonEditor";
import { useDraft } from "../lib/useDraft";
import type { AgentBody } from "../lib/types";
import { StringList, usePublished } from "./editorUtils";

const SECTIONS: SectionDef[] = [
  { id: "general", label: "General", paths: ["/name", "/slug", "/description", "/objective", "/tags", "/execution/mode"] },
  { id: "model", label: "Model", paths: ["/model"] },
  { id: "instructions", label: "Instructions", paths: ["/instructions"] },
  { id: "skills", label: "Skills", paths: ["/skills"] },
  { id: "tools", label: "Tools & MCP", paths: ["/tools"] },
  { id: "context", label: "Context & memory", paths: ["/context", "/memory"] },
  { id: "io", label: "Inputs & outputs", paths: ["/inputSchema", "/outputSchema", "/outputMode"] },
  { id: "execution", label: "Execution", paths: ["/execution"] },
  { id: "guardrails", label: "Guardrails", paths: ["/policy"] },
  { id: "evaluation", label: "Evaluation", paths: ["/evaluators"] },
  { id: "export", label: "Export", paths: [] },
];

export function AgentEditor() {
  const { id } = useParams();
  const navigate = useNavigate();
  const ctrl = useDraft(id);
  const [active, setActive] = useState("general");
  const body = ctrl.body as unknown as AgentBody;

  const set = (patch: Partial<AgentBody>) => ctrl.setBody({ ...(ctrl.body as any), ...patch });
  const err = (p: string) => ctrl.errorByPath[p];

  // Test saves the current draft (ephemeral snapshot) then opens the Playground.
  async function onTest() {
    await ctrl.saveNow();
    if (id) navigate(`/playground/${id}`);
  }

  return (
    <EditorShell
      ctrl={ctrl}
      kindLabel="Agent"
      sections={SECTIONS}
      active={active}
      onActive={setActive}
      backTo="/agents"
      onTest={onTest}
      inspector={<Composition body={body} />}
    >
      {active === "general" && <General body={body} set={set} err={err} />}
      {active === "model" && <ModelSection body={body} set={set} err={err} />}
      {active === "instructions" && <Instructions body={body} set={set} err={err} />}
      {active === "skills" && <Skills body={body} set={set} />}
      {active === "tools" && <Tools body={body} set={set} />}
      {active === "context" && <Context body={body} set={set} />}
      {active === "io" && <InputsOutputs body={body} set={set} err={err} />}
      {active === "execution" && <Execution body={body} set={set} />}
      {active === "guardrails" && <Guardrails body={body} set={set} />}
      {active === "evaluation" && <Evaluation body={body} set={set} />}
      {active === "export" && id && (
        <ExportPanel
          id={id}
          blurb="Generate runnable scaffolding for this agent. Tool bodies are emitted as stubs to implement; the model, instructions (incl. always-on skills) and attached MCP servers are wired in."
          formats={[
            { format: "google_adk", label: "Google ADK", hint: "Python — google.adk" },
            { format: "langchain", label: "LangChain", hint: "Python — langchain / langgraph" },
            { format: "json", label: "JSON", hint: "Raw definition" },
          ]}
        />
      )}
    </EditorShell>
  );
}

type SetFn = (patch: Partial<AgentBody>) => void;
type ErrFn = (p: string) => string | undefined;

function General({ body, set, err }: { body: AgentBody; set: SetFn; err: ErrFn }) {
  return (
    <div className="form">
      <h2 className="form__title">General</h2>
      <Field label="Name" required error={err("/name")}>
        <TextInput value={body.name ?? ""} onChange={(e) => set({ name: e.target.value })} />
      </Field>
      <Field label="Slug" help="Stable, unique within the workspace.">
        <TextInput value={body.slug ?? ""} onChange={(e) => set({ slug: e.target.value })} />
      </Field>
      <Field label="Description">
        <TextInput
          value={body.description ?? ""}
          onChange={(e) => set({ description: e.target.value })}
        />
      </Field>
      <Field label="Objective" required error={err("/objective")} help="What this agent should accomplish.">
        <TextArea
          rows={3}
          value={body.objective ?? ""}
          onChange={(e) => set({ objective: e.target.value })}
        />
      </Field>
      <Field label="Execution mode" help="Single-shot or adaptive (bounded multi-turn).">
        <Select
          value={body.execution?.mode ?? "adaptive"}
          onChange={(e) => set({ execution: { ...body.execution, mode: e.target.value as any } })}
        >
          <option value="adaptive">Adaptive</option>
          <option value="single">Single</option>
        </Select>
      </Field>
      <Field label="Tags">
        <StringList values={body.tags ?? []} onChange={(tags) => set({ tags })} placeholder="Add tag…" />
      </Field>
    </div>
  );
}

function ModelSection({ body, set, err }: { body: AgentBody; set: SetFn; err: ErrFn }) {
  const models = usePublished("model");
  const model = body.model ?? { profileId: "", version: null };
  return (
    <div className="form">
      <h2 className="form__title">Model</h2>
      <Field label="Model profile" required error={err("/model/profileId")} help="Only published profiles can be pinned.">
        <Select
          value={model.profileId}
          onChange={(e) => {
            const m = models.find((x) => x.id === e.target.value);
            set({ model: { ...model, profileId: e.target.value, version: m?.latestVersion ?? null } });
          }}
        >
          <option value="">— Select a model —</option>
          {models.map((m) => (
            <option key={m.id} value={m.id}>
              {m.name} (v{m.latestVersion})
            </option>
          ))}
        </Select>
      </Field>
      <Field label="Pinned version" help="Resolved at publish if left blank.">
        <TextInput className="input mono" value={model.version ?? ""} readOnly />
      </Field>
      <Field label="Temperature" help="Optional; only if the provider supports it.">
        <TextInput
          type="number"
          step="0.1"
          min="0"
          max="2"
          value={model.temperature ?? ""}
          onChange={(e) =>
            set({ model: { ...model, temperature: e.target.value === "" ? undefined : Number(e.target.value) } })
          }
        />
      </Field>
      <Field label="Fallback profile" help="Optional profile used if the primary is unavailable.">
        <Select
          value={model.fallbackProfileId ?? ""}
          onChange={(e) => set({ model: { ...model, fallbackProfileId: e.target.value || undefined } })}
        >
          <option value="">— None —</option>
          {models
            .filter((m) => m.id !== model.profileId)
            .map((m) => (
              <option key={m.id} value={m.id}>
                {m.name}
              </option>
            ))}
        </Select>
      </Field>
    </div>
  );
}

function Instructions({ body, set, err }: { body: AgentBody; set: SetFn; err: ErrFn }) {
  const vars = extractVars(body.instructions ?? "");
  const declared = new Set(Object.keys((body.inputSchema as any)?.properties ?? {}));
  return (
    <div className="form">
      <h2 className="form__title">Instructions</h2>
      <Field
        label="System instructions (Markdown)"
        required
        error={err("/instructions")}
        help="Use {{variable}} for templated inputs. User data never becomes system instructions."
      >
        <TextArea
          rows={16}
          className="input input--area mono"
          value={body.instructions ?? ""}
          onChange={(e) => set({ instructions: e.target.value })}
        />
      </Field>
      {vars.length > 0 && (
        <div className="hintbox">
          <strong>Template variables:</strong>{" "}
          {vars.map((v) => (
            <span key={v} className={`chip${declared.has(v) ? "" : " chip--warn"}`}>
              <span className="mono">{v}</span>
              {!declared.has(v) && <span title="Not declared in inputSchema"> ⚠</span>}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

function Skills({ body, set }: { body: AgentBody; set: SetFn }) {
  const available = usePublished("skill");
  const skills = body.skills ?? [];
  function add(id: string) {
    const s = available.find((x) => x.id === id);
    if (!s || skills.some((k) => k.id === id)) return;
    set({ skills: [...skills, { id, version: s.latestVersion!, activation: "on_demand" }] });
  }
  return (
    <div className="form">
      <h2 className="form__title">Skills</h2>
      <p className="form__hint">Attach exact published skill versions and choose an activation policy.</p>
      <RefAdder available={available} onAdd={add} label="Add skill" />
      <div className="reflist">
        {skills.map((s, i) => (
          <div key={s.id} className="refrow">
            <div className="refrow__main">
              <span className="refrow__name">{available.find((a) => a.id === s.id)?.name ?? s.id}</span>
              <span className="mono refrow__ver">v{s.version}</span>
            </div>
            <Select
              value={s.activation}
              onChange={(e) => {
                const next = [...skills];
                next[i] = { ...s, activation: e.target.value as any };
                set({ skills: next });
              }}
            >
              <option value="on_demand">On demand</option>
              <option value="always">Always</option>
            </Select>
            <button className="link link--danger" onClick={() => set({ skills: skills.filter((x) => x.id !== s.id) })}>
              Remove
            </button>
          </div>
        ))}
        {skills.length === 0 && <div className="reflist__empty">No skills attached.</div>}
      </div>
    </div>
  );
}

function Tools({ body, set }: { body: AgentBody; set: SetFn }) {
  const available = usePublished("tool");
  const mcpAvailable = usePublished("mcp");
  const tools = body.tools ?? [];
  const mcpServers = body.mcpServers ?? [];
  function add(id: string) {
    const t = available.find((x) => x.id === id);
    if (!t || tools.some((k) => k.id === id)) return;
    set({ tools: [...tools, { id, version: t.latestVersion!, scopes: [], approval: "on_write" }] });
  }
  function addMcp(id: string) {
    const m = mcpAvailable.find((x) => x.id === id);
    if (!m || mcpServers.some((k) => k.id === id)) return;
    set({ mcpServers: [...mcpServers, { id, version: m.latestVersion!, approval: "never" }] });
  }
  return (
    <div className="form">
      <h2 className="form__title">Tools & MCP</h2>
      <p className="form__hint">
        Grant individual tool IDs with an approval policy. Inferred requirements are shown but never auto-granted.
      </p>
      <RefAdder available={available} onAdd={add} label="Grant tool" />
      <div className="reflist">
        {tools.map((t, i) => (
          <div key={t.id} className="refrow refrow--tall">
            <div className="refrow__main">
              <span className="refrow__name">{available.find((a) => a.id === t.id)?.name ?? t.id}</span>
              <span className="mono refrow__ver">v{t.version}</span>
            </div>
            <Field label="Approval">
              <Select
                value={t.approval}
                onChange={(e) => {
                  const next = [...tools];
                  next[i] = { ...t, approval: e.target.value as any };
                  set({ tools: next });
                }}
              >
                <option value="never">Never</option>
                <option value="on_write">On write</option>
                <option value="always">Always</option>
              </Select>
            </Field>
            <Field label="Scopes">
              <StringList
                values={t.scopes ?? []}
                onChange={(scopes) => {
                  const next = [...tools];
                  next[i] = { ...t, scopes };
                  set({ tools: next });
                }}
                placeholder="e.g. workspace:read"
              />
            </Field>
            <button className="link link--danger" onClick={() => set({ tools: tools.filter((x) => x.id !== t.id) })}>
              Remove
            </button>
          </div>
        ))}
        {tools.length === 0 && <div className="reflist__empty">No tools granted.</div>}
      </div>

      <h3 className="form__subtitle">MCP servers</h3>
      <p className="form__hint">
        Attach published MCP servers; at run time their tools are discovered and offered to the agent. Only local
        (stdio) servers run in this build. The approval policy governs the server's tools (they may have side effects).
      </p>
      <RefAdder available={mcpAvailable} onAdd={addMcp} label="Attach MCP server" />
      <div className="reflist">
        {mcpServers.map((m, i) => (
          <div key={m.id} className="refrow refrow--tall">
            <div className="refrow__main">
              <span className="refrow__name">{mcpAvailable.find((a) => a.id === m.id)?.name ?? m.id}</span>
              <span className="mono refrow__ver">v{m.version}</span>
            </div>
            <Field label="Approval (its tools)">
              <Select
                value={m.approval ?? "never"}
                onChange={(e) => {
                  const next = [...mcpServers];
                  next[i] = { ...m, approval: e.target.value as any };
                  set({ mcpServers: next });
                }}
              >
                <option value="never">Never</option>
                <option value="on_write">On write</option>
                <option value="always">Always</option>
              </Select>
            </Field>
            <button className="link link--danger" onClick={() => set({ mcpServers: mcpServers.filter((x) => x.id !== m.id) })}>
              Remove
            </button>
          </div>
        ))}
        {mcpServers.length === 0 && <div className="reflist__empty">No MCP servers attached.</div>}
      </div>
    </div>
  );
}

function Context({ body, set }: { body: AgentBody; set: SetFn }) {
  const ctx = body.context ?? { sources: [], maxRetrievedChunks: 6 };
  const mem = body.memory ?? { working: true, persistent: false };
  const available = usePublished("knowledge");
  const sources = ctx.sources ?? [];
  function addSource(id: string) {
    const k = available.find((x) => x.id === id);
    if (!k || sources.some((s) => s.id === id)) return;
    set({ context: { ...ctx, sources: [...sources, { id, version: k.latestVersion! }] } });
  }
  return (
    <div className="form">
      <h2 className="form__title">Context & memory</h2>
      <Field label="Max retrieved chunks" help="Upper bound on retrieved knowledge snippets per turn.">
        <TextInput
          type="number"
          min="0"
          value={ctx.maxRetrievedChunks}
          onChange={(e) => set({ context: { ...ctx, maxRetrievedChunks: Number(e.target.value) } })}
        />
      </Field>
      <Field label="Knowledge sources" help="Attach published knowledge; the harness retrieves it into context.">
        {available.length === 0 ? (
          <div className="reflist__empty">No published knowledge sources yet.</div>
        ) : (
          <RefAdder available={available} onAdd={addSource} label="Attach source" />
        )}
        <div className="reflist">
          {sources.map((s) => (
            <div key={s.id} className="refrow">
              <span className="refrow__name">{available.find((a) => a.id === s.id)?.name ?? s.id}</span>
              <span className="mono refrow__ver">v{s.version}</span>
              <button className="link link--danger" onClick={() => set({ context: { ...ctx, sources: sources.filter((x) => x.id !== s.id) } })}>
                Remove
              </button>
            </div>
          ))}
        </div>
      </Field>
      <div className="toggles">
        <label className="toggle">
          <input
            type="checkbox"
            checked={mem.working}
            onChange={(e) => set({ memory: { ...mem, working: e.target.checked } })}
          />
          Working memory (default)
        </label>
        <label className="toggle">
          <input
            type="checkbox"
            checked={mem.persistent}
            onChange={(e) => set({ memory: { ...mem, persistent: e.target.checked } })}
          />
          Persistent memory (opt-in, scoped)
        </label>
      </div>
    </div>
  );
}

function InputsOutputs({ body, set, err }: { body: AgentBody; set: SetFn; err: ErrFn }) {
  return (
    <div className="form">
      <h2 className="form__title">Inputs & outputs</h2>
      <Field label="Output mode" help="Structured output is validated against the schema.">
        <Select value={body.outputMode ?? "structured"} onChange={(e) => set({ outputMode: e.target.value as any })}>
          <option value="structured">Structured (JSON)</option>
          <option value="text">Text</option>
        </Select>
      </Field>
      <Field label="Input schema (JSON Schema 2020-12)" required error={err("/inputSchema")}>
        <JsonEditor value={body.inputSchema as any} onChange={(v) => set({ inputSchema: v as any })} ariaLabel="Input schema" />
      </Field>
      <Field label="Output schema (JSON Schema 2020-12)" required error={err("/outputSchema")}>
        <JsonEditor value={body.outputSchema as any} onChange={(v) => set({ outputSchema: v as any })} ariaLabel="Output schema" />
      </Field>
    </div>
  );
}

function Execution({ body, set }: { body: AgentBody; set: SetFn }) {
  const ex = body.execution;
  const num = (k: keyof AgentBody["execution"], label: string, help?: string) => (
    <Field label={label} help={help}>
      <TextInput
        type="number"
        min="0"
        value={ex[k] as number}
        onChange={(e) => set({ execution: { ...ex, [k]: Number(e.target.value) } })}
      />
    </Field>
  );
  return (
    <div className="form">
      <h2 className="form__title">Execution</h2>
      <p className="form__hint">Hard limits are enforced by the harness at run time.</p>
      <div className="grid2">
        {num("maxTurns", "Max model turns")}
        {num("maxToolCalls", "Max tool calls")}
        {num("maxRetries", "Max transient retries")}
        {num("timeoutMs", "Total wall time (ms)")}
        {num("maxInputTokens", "Input token budget")}
        {num("maxOutputTokens", "Output token budget")}
      </div>
      <label className="toggle">
        <input type="checkbox" checked={ex.streaming} onChange={(e) => set({ execution: { ...ex, streaming: e.target.checked } })} />
        Stream model output
      </label>
    </div>
  );
}

function Guardrails({ body, set }: { body: AgentBody; set: SetFn }) {
  const p = body.policy;
  return (
    <div className="form">
      <h2 className="form__title">Guardrails</h2>
      <p className="form__hint">Default-deny. Effective permission is the intersection of workspace, agent and tool policy.</p>
      <Field label="Side effects">
        <Select value={p.sideEffects} onChange={(e) => set({ policy: { ...p, sideEffects: e.target.value as any } })}>
          <option value="approval_required">Approval required (default)</option>
          <option value="allowed">Allowed under scopes</option>
          <option value="none">None (read-only)</option>
        </Select>
      </Field>
      <Field label="Network egress allowlist" help="Empty means no network access.">
        <StringList values={p.networkAllowlist ?? []} onChange={(networkAllowlist) => set({ policy: { ...p, networkAllowlist } })} placeholder="e.g. api.example.com" />
      </Field>
      <Field label="Filesystem roots" help="Empty means no filesystem access.">
        <StringList values={p.filesystemRoots ?? []} onChange={(filesystemRoots) => set({ policy: { ...p, filesystemRoots } })} placeholder="e.g. /workspace/docs" />
      </Field>
      <Field label="Secret references" help="Names only; values live in the OS keychain.">
        <StringList values={p.secretRefs ?? []} onChange={(secretRefs) => set({ policy: { ...p, secretRefs } })} placeholder="e.g. OPENAI_API_KEY" />
      </Field>
      <Field label="Retention (days)">
        <TextInput
          type="number"
          min="0"
          value={body.retentionDays ?? 30}
          onChange={(e) => set({ retentionDays: Number(e.target.value) })}
        />
      </Field>
    </div>
  );
}

function Evaluation({ body, set }: { body: AgentBody; set: SetFn }) {
  const available = usePublished("evaluator");
  const evals = body.evaluators ?? [];
  function add(id: string) {
    const ev = available.find((x) => x.id === id);
    if (!ev || evals.some((k) => k.id === id)) return;
    set({ evaluators: [...evals, { id, version: ev.latestVersion!, blocking: true }] });
  }
  return (
    <div className="form">
      <h2 className="form__title">Evaluation</h2>
      <p className="form__hint">Attach evaluator versions; blocking evaluators gate a successful run.</p>
      {available.length === 0 ? (
        <div className="reflist__empty">No published evaluators yet (Milestone 3).</div>
      ) : (
        <RefAdder available={available} onAdd={add} label="Add evaluator" />
      )}
      <div className="reflist">
        {evals.map((ev, i) => (
          <div key={ev.id} className="refrow">
            <div className="refrow__main">
              <span className="refrow__name">{available.find((a) => a.id === ev.id)?.name ?? ev.id}</span>
              <span className="mono refrow__ver">v{ev.version}</span>
            </div>
            <label className="toggle">
              <input
                type="checkbox"
                checked={ev.blocking}
                onChange={(e) => {
                  const next = [...evals];
                  next[i] = { ...ev, blocking: e.target.checked };
                  set({ evaluators: next });
                }}
              />
              Blocking
            </label>
            <button className="link link--danger" onClick={() => set({ evaluators: evals.filter((x) => x.id !== ev.id) })}>
              Remove
            </button>
          </div>
        ))}
      </div>
    </div>
  );
}

// --- inspector + small helpers ------------------------------------------

function Composition({ body }: { body: AgentBody }) {
  const rows: [string, string][] = [
    ["Model", body.model?.profileId ? `v${body.model.version ?? "latest"}` : "None"],
    ["Skills", `${body.skills?.length ?? 0} attached`],
    ["Tools", `${body.tools?.length ?? 0} granted`],
    ["Memory", body.memory?.persistent ? "Working + persistent" : "Working only"],
    ["Evaluators", `${body.evaluators?.length ?? 0} enabled`],
    ["Output", body.outputMode === "structured" ? "JSON schema" : "Text"],
    ["Policy", policyLabel(body)],
    ["Mode", body.execution?.mode ?? "adaptive"],
  ];
  return (
    <div className="composition">
      <h3 className="composition__title">COMPOSITION</h3>
      {rows.map(([k, v]) => (
        <div key={k} className="composition__row">
          <span className="composition__key">{k}</span>
          <span className="composition__val">{v}</span>
        </div>
      ))}
    </div>
  );
}

function policyLabel(body: AgentBody): string {
  const p = body.policy;
  if (!p) return "Restricted";
  if (p.sideEffects === "none") return "Read-only";
  if (p.sideEffects === "approval_required") return "Restricted";
  return "Permissive";
}

function RefAdder({
  available,
  onAdd,
  label,
}: {
  available: { id: string; name: string; latestVersion: string | null }[];
  onAdd: (id: string) => void;
  label: string;
}) {
  const [sel, setSel] = useState("");
  return (
    <div className="refadder">
      <Select value={sel} onChange={(e) => setSel(e.target.value)}>
        <option value="">{available.length ? "— Select —" : "No published options"}</option>
        {available.map((a) => (
          <option key={a.id} value={a.id}>
            {a.name} (v{a.latestVersion})
          </option>
        ))}
      </Select>
      <Button
        onClick={() => {
          if (sel) {
            onAdd(sel);
            setSel("");
          }
        }}
      >
        {label}
      </Button>
    </div>
  );
}

function extractVars(text: string): string[] {
  const out: string[] = [];
  const re = /\{\{\s*([a-zA-Z0-9_.]+)\s*\}\}/g;
  let m;
  while ((m = re.exec(text))) {
    if (!out.includes(m[1])) out.push(m[1]);
  }
  return out;
}
