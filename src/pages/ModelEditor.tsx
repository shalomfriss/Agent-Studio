// Model profile editor (spec §6). Register provider adapter, model identifier,
// endpoint/credential references, capability flags, context capacity and the
// full LiteLLM / OpenAI-compatible completion parameter set. Expose only
// supported controls; a "fake" provider needs no credentials.

import { useState, type ChangeEvent } from "react";
import { useParams } from "react-router-dom";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { Field, TextInput, TextArea, Select, Button } from "../components/ui/controls";
import { useDraft } from "../lib/useDraft";
import { api, toAppError } from "../lib/api";
import { useToast } from "../lib/toast";
import type { ModelBody, ModelParams } from "../lib/types";

const SECTIONS: SectionDef[] = [
  { id: "general", label: "General", paths: ["/name", "/slug", "/description", "/provider", "/modelId", "/apiBase", "/credentialRef", "/endpointRef"] },
  { id: "parameters", label: "Parameters", paths: ["/params"] },
  { id: "capabilities", label: "Capabilities", paths: ["/capabilities", "/contextLimit"] },
];

// Providers that speak the OpenAI wire format against a configurable base URL.
const OPENAI_COMPATIBLE = new Set(["litellm", "openai"]);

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
  const provider = body.provider ?? "fake";
  const showApiBase = OPENAI_COMPATIBLE.has(provider);
  const isLitellm = provider === "litellm";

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
          <Field label="Provider" required error={err("/provider")} help='Adapter key. Use "fake" for deterministic local tests; "litellm" routes through a LiteLLM proxy/gateway to any model.'>
            <Select value={provider} onChange={(e) => set({ provider: e.target.value })}>
              <option value="fake">offline (deterministic, no network)</option>
              <option value="litellm">litellm (OpenAI-compatible proxy/gateway)</option>
              <option value="anthropic">anthropic (API)</option>
              <option value="openai">openai (API / compatible)</option>
              <option value="claude-cli">claude-cli (local Claude Code)</option>
              <option value="codex-cli">codex-cli (local Codex)</option>
            </Select>
          </Field>
          <Field
            label="Model identifier"
            required
            error={err("/modelId")}
            help={isLitellm ? "LiteLLM model string, e.g. anthropic/claude-opus-4-8 or openai/gpt-4o." : "Provider model id, e.g. claude-opus-4-8."}
          >
            <TextInput className="input mono" value={body.modelId ?? ""} onChange={(e) => set({ modelId: e.target.value })} />
          </Field>
          {showApiBase && (
            <Field
              label="API base URL"
              error={err("/apiBase")}
              help={isLitellm ? "LiteLLM proxy/gateway root (default http://localhost:4000). /chat/completions is appended." : "Optional OpenAI-compatible endpoint (OpenRouter, Together, vLLM, Ollama). Leave blank for api.openai.com."}
            >
              <TextInput
                className="input mono"
                placeholder={isLitellm ? "http://localhost:4000" : "https://api.openai.com/v1"}
                value={body.apiBase ?? ""}
                onChange={(e) => set({ apiBase: e.target.value || null })}
              />
            </Field>
          )}
          <Field label="Description">
            <TextInput value={body.description ?? ""} onChange={(e) => set({ description: e.target.value })} />
          </Field>
          <Field
            label="Credential reference"
            error={err("/credentialRef")}
            help={isLitellm ? "Keychain secret holding the gateway key. Optional — leave blank for a keyless local proxy." : "Keychain secret name. Not required for the fake adapter or local CLIs."}
          >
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
              {provider === "fake"
                ? "The fake provider needs no credentials."
                : isLitellm
                ? "Pings the LiteLLM gateway at the base URL above."
                : "Does a minimal round-trip using the keychain secret named above."}
            </span>
          </div>
        </div>
      )}

      {active === "parameters" && <ParamsSection body={body} set={set} />}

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
        </div>
      )}
    </EditorShell>
  );
}

// --- Parameters section ----------------------------------------------------

function ParamsSection({ body, set }: { body: ModelBody; set: (patch: Partial<ModelBody>) => void }) {
  const params: ModelParams = body.params ?? {};
  const setParam = (patch: Partial<ModelParams>) => set({ params: { ...params, ...patch } });

  const [stopText, setStopText] = useState((params.stop ?? []).join("\n"));
  const [headersText, setHeadersText] = useState(
    Object.entries(params.extraHeaders ?? {}).map(([k, v]) => `${k}: ${v}`).join("\n")
  );
  const [extraText, setExtraText] = useState(
    params.extraParams && Object.keys(params.extraParams).length ? JSON.stringify(params.extraParams, null, 2) : ""
  );
  const [extraErr, setExtraErr] = useState<string | undefined>();

  const num = (v: number | null | undefined) => (v === null || v === undefined ? "" : String(v));
  const onNum = (k: keyof ModelParams) => (e: ChangeEvent<HTMLInputElement>) =>
    setParam({ [k]: e.target.value === "" ? null : Number(e.target.value) } as Partial<ModelParams>);
  const onSel = (k: keyof ModelParams) => (e: ChangeEvent<HTMLSelectElement>) =>
    setParam({ [k]: e.target.value === "" ? null : (e.target.value as any) } as Partial<ModelParams>);

  function onStop(text: string) {
    setStopText(text);
    setParam({ stop: text.split("\n").map((s) => s.trim()).filter(Boolean) });
  }
  function onHeaders(text: string) {
    setHeadersText(text);
    const extraHeaders: Record<string, string> = {};
    for (const line of text.split("\n")) {
      const i = line.indexOf(":");
      if (i > 0) {
        const name = line.slice(0, i).trim();
        if (name) extraHeaders[name] = line.slice(i + 1).trim();
      }
    }
    setParam({ extraHeaders });
  }
  function onExtra(text: string) {
    setExtraText(text);
    if (!text.trim()) {
      setExtraErr(undefined);
      setParam({ extraParams: {} });
      return;
    }
    try {
      const parsed = JSON.parse(text);
      if (typeof parsed !== "object" || Array.isArray(parsed) || parsed === null) {
        setExtraErr("Must be a JSON object");
        return;
      }
      setExtraErr(undefined);
      setParam({ extraParams: parsed });
    } catch (e) {
      setExtraErr((e as Error).message);
    }
  }

  return (
    <div className="form">
      <h2 className="form__title">Parameters</h2>
      <p className="form__hint">
        LiteLLM / OpenAI-compatible completion parameters pinned on this profile and sent with every request. Leave a
        field blank to use the provider default. An agent's own temperature, if set, overrides the one here.
      </p>

      <div className="grid2">
        <Field label="Temperature" help="0–2. Higher = more random.">
          <TextInput type="number" step="0.1" min="0" max="2" value={num(params.temperature)} onChange={onNum("temperature")} />
        </Field>
        <Field label="Max tokens" help="Max output tokens per response.">
          <TextInput type="number" min="1" value={num(params.maxTokens)} onChange={onNum("maxTokens")} />
        </Field>
        <Field label="Top P" help="0–1 nucleus sampling.">
          <TextInput type="number" step="0.05" min="0" max="1" value={num(params.topP)} onChange={onNum("topP")} />
        </Field>
        <Field label="Top K" help="Top-k sampling (providers that support it).">
          <TextInput type="number" min="0" value={num(params.topK)} onChange={onNum("topK")} />
        </Field>
        <Field label="Frequency penalty" help="-2 to 2.">
          <TextInput type="number" step="0.1" min="-2" max="2" value={num(params.frequencyPenalty)} onChange={onNum("frequencyPenalty")} />
        </Field>
        <Field label="Presence penalty" help="-2 to 2.">
          <TextInput type="number" step="0.1" min="-2" max="2" value={num(params.presencePenalty)} onChange={onNum("presencePenalty")} />
        </Field>
        <Field label="Seed" help="Deterministic sampling seed.">
          <TextInput type="number" value={num(params.seed)} onChange={onNum("seed")} />
        </Field>
        <Field label="N" help="Number of completions to generate.">
          <TextInput type="number" min="1" value={num(params.n)} onChange={onNum("n")} />
        </Field>
        <Field label="Response format" help="Default = JSON object (structured output is schema-validated).">
          <Select value={params.responseFormat ?? ""} onChange={onSel("responseFormat")}>
            <option value="">default (json_object)</option>
            <option value="json_object">json_object</option>
            <option value="json_schema">json_schema</option>
            <option value="text">text</option>
          </Select>
        </Field>
        <Field label="Reasoning effort" help="Reasoning models only.">
          <Select value={params.reasoningEffort ?? ""} onChange={onSel("reasoningEffort")}>
            <option value="">—</option>
            <option value="low">low</option>
            <option value="medium">medium</option>
            <option value="high">high</option>
          </Select>
        </Field>
      </div>

      <Field label="Stop sequences" help="One per line.">
        <TextArea rows={3} className="input input--area mono" value={stopText} onChange={(e) => onStop(e.target.value)} />
      </Field>
      <Field label="Extra headers" help="One `Name: value` per line. Sent with each request (gateway routing hints, etc.).">
        <TextArea rows={3} className="input input--area mono" value={headersText} onChange={(e) => onHeaders(e.target.value)} />
      </Field>
      <Field label="Extra parameters (JSON)" help="Provider-specific kwargs merged verbatim into the request body." error={extraErr}>
        <TextArea rows={5} className="input input--area mono" placeholder='{ "logit_bias": { "50256": -100 } }' value={extraText} onChange={(e) => onExtra(e.target.value)} />
      </Field>
    </div>
  );
}

function ModelSummary({ body }: { body: ModelBody }) {
  const caps = body.capabilities ?? { tools: false, structuredOutput: false, streaming: false, reasoning: false };
  const enabled = Object.entries(caps)
    .filter(([, v]) => v)
    .map(([k]) => k);
  const p = body.params ?? {};
  const temp = p.temperature ?? body.defaultTemperature;
  const rows: [string, string][] = [
    ["Provider", body.provider ?? "fake"],
    ["Model", body.modelId || "—"],
    ...(body.apiBase ? ([["API base", body.apiBase]] as [string, string][]) : []),
    ["Context", `${(body.contextLimit ?? 0).toLocaleString()} tok`],
    ["Temperature", temp === null || temp === undefined ? "default" : String(temp)],
    ...(p.maxTokens ? ([["Max tokens", String(p.maxTokens)]] as [string, string][]) : []),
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
