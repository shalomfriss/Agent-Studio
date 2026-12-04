// Tool & MCP editor (spec §6). Tool definition: schemas, adapter kind, operation
// class (read/write/destructive), timeout and retry safety.

import { useState } from "react";
import { useParams } from "react-router-dom";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { Field, TextInput, Select } from "../components/ui/controls";
import { JsonEditor } from "../components/ui/JsonEditor";
import { useDraft } from "../lib/useDraft";
import type { ToolBody } from "../lib/types";
import { StringList } from "./editorUtils";

const SECTIONS: SectionDef[] = [
  { id: "general", label: "General", paths: ["/name", "/slug", "/description", "/operation", "/adapter", "/adapterRef"] },
  { id: "schemas", label: "Schemas", paths: ["/inputSchema", "/outputSchema"] },
  { id: "policy", label: "Policy", paths: ["/scopes", "/timeoutMs", "/idempotent"] },
];

export function ToolEditor() {
  const { id } = useParams();
  const ctrl = useDraft(id);
  const [active, setActive] = useState("general");
  const body = ctrl.body as unknown as ToolBody;
  const set = (patch: Partial<ToolBody>) => ctrl.setBody({ ...(ctrl.body as any), ...patch });
  const err = (p: string) => ctrl.errorByPath[p];

  return (
    <EditorShell
      ctrl={ctrl}
      kindLabel="Tool"
      sections={SECTIONS}
      active={active}
      onActive={setActive}
      backTo="/tools"
      inspector={<ToolSummary body={body} />}
    >
      {active === "general" && (
        <div className="form">
          <h2 className="form__title">General</h2>
          <Field label="Name" required error={err("/name")}>
            <TextInput value={body.name ?? ""} onChange={(e) => set({ name: e.target.value })} />
          </Field>
          <Field label="Slug">
            <TextInput value={body.slug ?? ""} onChange={(e) => set({ slug: e.target.value })} />
          </Field>
          <Field label="Description">
            <TextInput value={body.description ?? ""} onChange={(e) => set({ description: e.target.value })} />
          </Field>
          <Field label="Operation class" help="Gate approvals: read / write / destructive.">
            <Select value={body.operation ?? "read"} onChange={(e) => set({ operation: e.target.value as any })}>
              <option value="read">Read</option>
              <option value="write">Write</option>
              <option value="destructive">Destructive</option>
            </Select>
          </Field>
          <Field label="Adapter kind">
            <Select value={body.adapter ?? "local"} onChange={(e) => set({ adapter: e.target.value as any })}>
              <option value="local">Local function</option>
              <option value="http">HTTP</option>
              <option value="mcp">MCP</option>
            </Select>
          </Field>
          <Field label="Adapter reference" help="Backing function / server id. Secrets resolved by the harness.">
            <TextInput className="input mono" value={body.adapterRef ?? ""} onChange={(e) => set({ adapterRef: e.target.value })} />
          </Field>
        </div>
      )}

      {active === "schemas" && (
        <div className="form">
          <h2 className="form__title">Schemas</h2>
          <Field label="Input schema (JSON Schema 2020-12)" required error={err("/inputSchema")}>
            <JsonEditor value={body.inputSchema as any} onChange={(v) => set({ inputSchema: v as any })} ariaLabel="Tool input schema" />
          </Field>
          <Field label="Output schema (optional)">
            <JsonEditor
              value={(body.outputSchema ?? {}) as any}
              onChange={(v) => set({ outputSchema: v as any })}
              ariaLabel="Tool output schema"
            />
          </Field>
        </div>
      )}

      {active === "policy" && (
        <div className="form">
          <h2 className="form__title">Policy</h2>
          <Field label="Operation scopes">
            <StringList values={body.scopes ?? []} onChange={(scopes) => set({ scopes })} placeholder="e.g. workspace:read" />
          </Field>
          <Field label="Timeout (ms)">
            <TextInput type="number" min="0" value={body.timeoutMs ?? 30000} onChange={(e) => set({ timeoutMs: Number(e.target.value) })} />
          </Field>
          <label className="toggle">
            <input type="checkbox" checked={!!body.idempotent} onChange={(e) => set({ idempotent: e.target.checked })} />
            Idempotent (safe to retry)
          </label>
        </div>
      )}
    </EditorShell>
  );
}

function ToolSummary({ body }: { body: ToolBody }) {
  const rows: [string, string][] = [
    ["Adapter", body.adapter ?? "local"],
    ["Operation", body.operation ?? "read"],
    ["Timeout", `${body.timeoutMs ?? 30000} ms`],
    ["Idempotent", body.idempotent ? "Yes" : "No"],
    ["Scopes", `${body.scopes?.length ?? 0}`],
  ];
  return (
    <div className="composition">
      <h3 className="composition__title">TOOL SUMMARY</h3>
      {rows.map(([k, v]) => (
        <div key={k} className="composition__row">
          <span className="composition__key">{k}</span>
          <span className="composition__val">{v}</span>
        </div>
      ))}
    </div>
  );
}
