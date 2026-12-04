// Model profile editor (spec §6). Register provider adapter, model identifier,
// endpoint/credential references, capability flags and context capacity. Expose
// only supported controls; a "fake" provider needs no credentials.

import { useState } from "react";
import { useParams } from "react-router-dom";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { Field, TextInput, Select, Button } from "../components/ui/controls";
import { useDraft } from "../lib/useDraft";
import { api, toAppError } from "../lib/api";
import { useToast } from "../lib/toast";
import type { ModelBody } from "../lib/types";

const SECTIONS: SectionDef[] = [
  { id: "general", label: "General", paths: ["/name", "/slug", "/description", "/provider", "/modelId", "/credentialRef", "/endpointRef"] },
  { id: "capabilities", label: "Capabilities", paths: ["/capabilities", "/contextLimit", "/defaultTemperature"] },
];

export function ModelEditor() {
  const { id } = useParams();
  const ctrl = useDraft(id);
  const toast = useToast();
  const [active, setActive] = useState("general");
  const [testing, setTesting] = useState(false);
  const body = ctrl.body as unknown as ModelBody;
  const set = (patch: Partial<ModelBody>) => ctrl.setBody({ ...(ctrl.body as any), ...patch });
  const err = (p: string) => ctrl.errorByPath[p];

  // Persist first (so provider/credentialRef are stored), then round-trip.
  async function testConnection() {
    if (!id) return;
    setTesting(true);
    try {
      await ctrl.saveNow();
      const msg = await api.testModelConnection(id);
      toast.success(msg);
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setTesting(false);
    }
  }
  const caps = body.capabilities ?? { tools: false, structuredOutput: false, streaming: false, reasoning: false };
  const setCap = (k: keyof ModelBody["capabilities"], v: boolean) => set({ capabilities: { ...caps, [k]: v } });

  return (
    <EditorShell
      ctrl={ctrl}
      kindLabel="Model profile"
      sections={SECTIONS}
      active={active}
      onActive={setActive}
      backTo="/models"
      inspector={<ModelSummary body={body} />}
    >
      {active === "general" && (
        <div className="form">
          <h2 className="form__title">General</h2>
          <Field label="Name" required error={err("/name")}>
            <TextInput value={body.name ?? ""} onChange={(e) => set({ name: e.target.value })} />
          </Field>
          <Field label="Provider" required error={err("/provider")} help='Adapter key. Use "fake" for deterministic local tests.'>
            <Select value={body.provider ?? "fake"} onChange={(e) => set({ provider: e.target.value })}>
              <option value="fake">offline (deterministic, no network)</option>
              <option value="anthropic">anthropic (API)</option>
              <option value="openai">openai (API)</option>
              <option value="claude-cli">claude-cli (local Claude Code)</option>
              <option value="codex-cli">codex-cli (local Codex)</option>
            </Select>
          </Field>
          <Field label="Model identifier" required error={err("/modelId")} help="Provider model id, e.g. claude-opus-4-8.">
            <TextInput className="input mono" value={body.modelId ?? ""} onChange={(e) => set({ modelId: e.target.value })} />
          </Field>
          <Field label="Description">
            <TextInput value={body.description ?? ""} onChange={(e) => set({ description: e.target.value })} />
          </Field>
          <Field label="Credential reference" error={err("/credentialRef")} help="Keychain secret name. Not required for the fake adapter.">
            <TextInput className="input mono" value={body.credentialRef ?? ""} onChange={(e) => set({ credentialRef: e.target.value || null })} />
          </Field>
          <Field label="Endpoint reference" help="Optional custom endpoint id.">
            <TextInput className="input mono" value={body.endpointRef ?? ""} onChange={(e) => set({ endpointRef: e.target.value || null })} />
          </Field>
          <div className="hintbox">
            <Button onClick={testConnection} disabled={testing}>
              {testing ? "Testing…" : "Test connection"}
            </Button>
            <span className="form__hint" style={{ margin: 0 }}>
              {body.provider === "fake"
                ? "The fake provider needs no credentials."
                : "Does a minimal round-trip using the keychain secret named above."}
            </span>
          </div>
        </div>
      )}

      {active === "capabilities" && (
        <div className="form">
          <h2 className="form__title">Capabilities</h2>
          <p className="form__hint">Only advertise what the provider actually supports; the harness validates compatibility.</p>
          <div className="toggles">
            <label className="toggle">
              <input type="checkbox" checked={caps.tools} onChange={(e) => setCap("tools", e.target.checked)} /> Tool calling
            </label>
            <label className="toggle">
              <input type="checkbox" checked={caps.structuredOutput} onChange={(e) => setCap("structuredOutput", e.target.checked)} /> Structured output
            </label>
            <label className="toggle">
              <input type="checkbox" checked={caps.streaming} onChange={(e) => setCap("streaming", e.target.checked)} /> Streaming
            </label>
            <label className="toggle">
              <input type="checkbox" checked={caps.reasoning} onChange={(e) => setCap("reasoning", e.target.checked)} /> Reasoning
            </label>
          </div>
          <Field label="Context capacity (tokens)">
            <TextInput type="number" min="0" value={body.contextLimit ?? 200000} onChange={(e) => set({ contextLimit: Number(e.target.value) })} />
          </Field>
          <Field label="Default temperature">
            <TextInput
              type="number"
              step="0.1"
              min="0"
              max="2"
              value={body.defaultTemperature ?? ""}
              onChange={(e) => set({ defaultTemperature: e.target.value === "" ? null : Number(e.target.value) })}
            />
          </Field>
        </div>
      )}
    </EditorShell>
  );
}

function ModelSummary({ body }: { body: ModelBody }) {
  const caps = body.capabilities ?? { tools: false, structuredOutput: false, streaming: false, reasoning: false };
  const enabled = Object.entries(caps)
    .filter(([, v]) => v)
    .map(([k]) => k);
  const rows: [string, string][] = [
    ["Provider", body.provider ?? "fake"],
    ["Model", body.modelId || "—"],
    ["Context", `${(body.contextLimit ?? 0).toLocaleString()} tok`],
    ["Capabilities", enabled.length ? enabled.join(", ") : "none"],
  ];
  return (
    <div className="composition">
      <h3 className="composition__title">MODEL PROFILE</h3>
      {rows.map(([k, v]) => (
        <div key={k} className="composition__row">
          <span className="composition__key">{k}</span>
          <span className="composition__val">{v}</span>
        </div>
      ))}
    </div>
  );
}
