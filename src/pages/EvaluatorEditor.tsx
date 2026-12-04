// Evaluator editor (spec §15). Define schema / rule / model-judge evaluators
// that agents attach and the harness runs after output. Blocking evaluators gate
// a successful run; advisory ones only report.

import { useState } from "react";
import { useParams } from "react-router-dom";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { Field, TextInput, TextArea, Select } from "../components/ui/controls";
import { JsonEditor } from "../components/ui/JsonEditor";
import { useDraft } from "../lib/useDraft";
import type { JsonObject, JsonValue } from "../lib/types";

const SECTIONS: SectionDef[] = [
  { id: "general", label: "General", paths: ["/name", "/slug", "/description", "/type", "/threshold", "/rubric"] },
  { id: "config", label: "Configuration", paths: ["/config"] },
];

export function EvaluatorEditor() {
  const { id } = useParams();
  const ctrl = useDraft(id);
  const [active, setActive] = useState("general");
  const body = ctrl.body as JsonObject;
  const type = String(body.type ?? "rule");
  const set = (patch: JsonObject) => ctrl.setBody({ ...(ctrl.body as any), ...patch });
  const err = (p: string) => ctrl.errorByPath[p];

  return (
    <EditorShell
      ctrl={ctrl}
      kindLabel="Evaluator"
      sections={SECTIONS}
      active={active}
      onActive={setActive}
      backTo="/evaluators"
      inspector={<Summary body={body} />}
    >
      {active === "general" && (
        <div className="form">
          <h2 className="form__title">General</h2>
          <Field label="Name" required error={err("/name")}>
            <TextInput value={String(body.name ?? "")} onChange={(e) => set({ name: e.target.value })} />
          </Field>
          <Field label="Slug">
            <TextInput value={String(body.slug ?? "")} onChange={(e) => set({ slug: e.target.value })} />
          </Field>
          <Field label="Description">
            <TextInput value={String(body.description ?? "")} onChange={(e) => set({ description: e.target.value })} />
          </Field>
          <Field label="Type" required error={err("/type")} help="Schema is deterministic; model judge is a bounded scored call.">
            <Select value={type} onChange={(e) => set({ type: e.target.value })}>
              <option value="rule">Rule (deterministic checks)</option>
              <option value="schema">Schema</option>
              <option value="model_judge">Model judge</option>
            </Select>
          </Field>
          {type === "model_judge" && (
            <>
              <Field label="Threshold" error={err("/threshold")} help="Pass when the score is at or above this (0–1).">
                <TextInput
                  type="number"
                  step="0.05"
                  min="0"
                  max="1"
                  value={Number(body.threshold ?? 0.5)}
                  onChange={(e) => set({ threshold: Number(e.target.value) })}
                />
              </Field>
              <Field label="Rubric" help="Guidance the judge scores against.">
                <TextArea rows={4} value={String(body.rubric ?? "")} onChange={(e) => set({ rubric: e.target.value })} />
              </Field>
            </>
          )}
        </div>
      )}

      {active === "config" && (
        <div className="form">
          <h2 className="form__title">Configuration</h2>
          {type === "rule" && (
            <p className="form__hint">
              Checks: <span className="mono">requiredKeys</span>, <span className="mono">minItems</span>,{" "}
              <span className="mono">contains</span>, <span className="mono">maxLength</span>. All must pass.
            </p>
          )}
          {type === "schema" && (
            <p className="form__hint">Provide <span className="mono">config.schema</span> (JSON Schema 2020-12).</p>
          )}
          {type === "model_judge" && (
            <p className="form__hint">The judge uses the rubric + threshold above; config is optional.</p>
          )}
          <Field label="config (JSON)" error={err("/config/checks") || err("/config/schema")}>
            <JsonEditor
              value={(body.config ?? {}) as JsonValue}
              onChange={(v) => set({ config: v as JsonObject })}
              rows={14}
              ariaLabel="Evaluator config JSON"
            />
          </Field>
        </div>
      )}
    </EditorShell>
  );
}

function Summary({ body }: { body: JsonObject }) {
  const type = String(body.type ?? "rule");
  const checks = (body.config as JsonObject)?.checks;
  const rows: [string, string][] = [
    ["Type", type],
    ["Threshold", type === "model_judge" ? String(body.threshold ?? 0.5) : "—"],
    ["Checks", Array.isArray(checks) ? String(checks.length) : "—"],
  ];
  return (
    <div className="composition">
      <h3 className="composition__title">EVALUATOR</h3>
      {rows.map(([k, v]) => (
        <div key={k} className="composition__row">
          <span className="composition__key">{k}</span>
          <span className="composition__val">{v}</span>
        </div>
      ))}
    </div>
  );
}
