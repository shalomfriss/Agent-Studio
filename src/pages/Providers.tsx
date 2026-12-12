// Providers — connect model backends so agents run on real models.
//
//   • API accounts (Claude/OpenAI): paste an API key (stored in the OS keychain).
//   • Local CLIs (Claude Code, Codex): no key — they use their own sign-in. The
//     app shells out to the installed `claude` / `codex` binary.
//
// The default provider runs every agent, overriding the offline fake adapter.

import { useCallback, useEffect, useState } from "react";
import { api, toAppError } from "../lib/api";
import type { ProviderConnection } from "../lib/types";
import { Field, TextInput, Button, Badge } from "../components/ui/controls";
import { useToast } from "../lib/toast";

const META: Record<string, { label: string; sub: string; keyHint?: string; modelHint: string; apiBaseHint?: string }> = {
  anthropic: { label: "Claude (Anthropic)", sub: "console.anthropic.com", keyHint: "sk-ant-…", modelHint: "claude-opus-4-8" },
  openai: { label: "OpenAI", sub: "platform.openai.com", keyHint: "sk-…", modelHint: "gpt-4o" },
  litellm: {
    label: "LiteLLM",
    sub: "OpenAI-compatible proxy / gateway",
    keyHint: "(optional) gateway key",
    modelHint: "anthropic/claude-opus-4-8",
    apiBaseHint: "http://localhost:4000",
  },
  "claude-cli": { label: "Claude Code CLI", sub: "local `claude` — uses your Claude login", modelHint: "(optional) claude-opus-4-8" },
  "codex-cli": { label: "Codex CLI", sub: "local `codex` — uses your ChatGPT/OpenAI login", modelHint: "(optional) model id" },
};

export function Providers() {
  const [providers, setProviders] = useState<ProviderConnection[]>([]);
  const toast = useToast();

  const refresh = useCallback(() => {
    api.listProviders().then(setProviders).catch((e) => toast.error(toAppError(e).message));
  }, [toast]);

  useEffect(() => refresh(), [refresh]);

  const api_ = providers.filter((p) => p.kind === "api");
  const cli = providers.filter((p) => p.kind === "cli");
  const anyDefault = providers.some((p) => p.isDefault);

  return (
    <div className="page">
      <div className="page__head">
        <h1 className="page__title">Providers</h1>
      </div>
      <p className="form__hint" style={{ marginTop: 0 }}>
        Connect a model backend and your agents run on real models. The default provider runs every agent — including
        ones still pointing at the offline adapter.
      </p>

      <h2 className="providers__section">Local CLIs — no key needed</h2>
      <p className="form__hint" style={{ marginTop: 0 }}>
        Use the official CLIs you’ve already installed and signed in to. The app runs them locally with your
        permissions; nothing leaves your machine except what the CLI itself sends.
      </p>
      <div className="providers">
        {cli.map((p) => (
          <ProviderCard key={p.provider} conn={p} onChange={refresh} />
        ))}
      </div>

      <h2 className="providers__section">API accounts</h2>
      <div className="providers">
        {api_.map((p) => (
          <ProviderCard key={p.provider} conn={p} onChange={refresh} />
        ))}
        <OfflineCard anyDefault={anyDefault} onChange={refresh} />
      </div>

      <div className="panel" style={{ marginTop: "var(--sp-4)" }}>
        <h2 className="panel__title">About subscriptions &amp; keys</h2>
        <p className="panel__hint">
          ChatGPT Plus / Claude Pro subscriptions have no sanctioned API — but their official CLIs do work here with
          your existing login (above). API keys from the developer console may be billed separately from your chat plan.
          CLI providers run their own tools, so they’re used for tool-free agents; use an API provider for agents that
          grant harness tools.
        </p>
      </div>
    </div>
  );
}

function ProviderCard({ conn, onChange }: { conn: ProviderConnection; onChange: () => void }) {
  const meta = META[conn.provider];
  const isCli = conn.kind === "cli";
  const isLitellm = conn.provider === "litellm";
  const [apiKey, setApiKey] = useState("");
  const [modelId, setModelId] = useState(conn.modelId);
  const [apiBase, setApiBase] = useState(conn.apiBase ?? "");
  const [busy, setBusy] = useState(false);
  const toast = useToast();

  useEffect(() => setModelId(conn.modelId), [conn.modelId]);
  useEffect(() => setApiBase(conn.apiBase ?? ""), [conn.apiBase]);

  // LiteLLM's key is optional, so being connected is tracked by its profile.
  const connected = isCli || isLitellm ? !!conn.modelProfileId : conn.hasKey;

  async function connect() {
    if (isCli && !conn.available) {
      toast.error(`The '${conn.provider === "claude-cli" ? "claude" : "codex"}' CLI wasn't found on PATH`);
      return;
    }
    if (isLitellm && !modelId.trim()) {
      toast.error("Enter a LiteLLM model string, e.g. anthropic/claude-opus-4-8");
      return;
    }
    if (!isCli && !isLitellm && !apiKey.trim()) {
      toast.error("Paste an API key first");
      return;
    }
    setBusy(true);
    try {
      await api.connectProvider(conn.provider, isCli ? "" : apiKey, modelId, isLitellm ? apiBase || undefined : undefined);
      setApiKey("");
      toast.success(`${meta.label} ${isCli ? "enabled" : "connected"}`);
      onChange();
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setBusy(false);
    }
  }

  async function act(fn: () => Promise<unknown>, ok?: string) {
    setBusy(true);
    try {
      const r = await fn();
      toast.success(typeof r === "string" ? r : ok ?? "Done");
      onChange();
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className={`providercard${conn.isDefault ? " providercard--default" : ""}`}>
      <div className="providercard__head">
        <span className="providercard__name">{meta.label}</span>
        {conn.isDefault ? (
          <Badge tone="accent">Default</Badge>
        ) : connected ? (
          <Badge tone="success">{isCli ? "Enabled" : "Connected"}</Badge>
        ) : isCli ? (
          <Badge tone={conn.available ? "success" : "neutral"}>{conn.available ? "Detected" : "Not found"}</Badge>
        ) : (
          <Badge tone="neutral">Not connected</Badge>
        )}
      </div>
      <p className="providercard__console mono">{meta.sub}</p>

      <Field label={isCli ? "Model (optional)" : "Model identifier"} help={`e.g. ${meta.modelHint}`}>
        <TextInput className="input mono" value={modelId} placeholder={isCli ? "CLI default" : ""} onChange={(e) => setModelId(e.target.value)} />
      </Field>
      {isLitellm && (
        <Field label="API base URL" help="LiteLLM proxy/gateway root. /chat/completions is appended.">
          <TextInput className="input mono" placeholder={meta.apiBaseHint} value={apiBase} onChange={(e) => setApiBase(e.target.value)} />
        </Field>
      )}
      {!isCli && (
        <Field
          label={isLitellm ? (conn.hasKey ? "Replace gateway key (optional)" : "Gateway key (optional)") : conn.hasKey ? "Replace API key" : "API key"}
          help={isLitellm ? "Stored in the OS keychain. Leave blank for a keyless local proxy." : "Stored in the OS keychain."}
        >
          <TextInput type="password" placeholder={meta.keyHint} value={apiKey} onChange={(e) => setApiKey(e.target.value)} />
        </Field>
      )}

      <div className="providercard__actions">
        <Button variant="primary" onClick={connect} disabled={busy || (isCli && !conn.available)}>
          {connected ? "Update" : isCli ? "Enable" : "Connect"}
        </Button>
        {connected && (
          <>
            <Button onClick={() => act(() => api.testProvider(conn.provider))} disabled={busy}>
              Test
            </Button>
            {!conn.isDefault && (
              <Button onClick={() => act(() => api.setDefaultProvider(conn.provider), "Set as default")} disabled={busy}>
                Make default
              </Button>
            )}
            <Button variant="danger" onClick={() => act(() => api.disconnectProvider(conn.provider), "Disconnected")} disabled={busy}>
              {isCli ? "Disable" : "Disconnect"}
            </Button>
          </>
        )}
      </div>
    </div>
  );
}

function OfflineCard({ anyDefault, onChange }: { anyDefault: boolean; onChange: () => void }) {
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  async function useOffline() {
    setBusy(true);
    try {
      await api.clearDefaultProvider();
      toast.success("Switched to the offline adapter");
      onChange();
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setBusy(false);
    }
  }
  return (
    <div className="providercard providercard--offline">
      <div className="providercard__head">
        <span className="providercard__name">Offline (deterministic)</span>
        {anyDefault ? <Badge tone="neutral">Inactive</Badge> : <Badge tone="warning">Default</Badge>}
      </div>
      <p className="providercard__console">
        The built-in fake adapter — no network, no credentials. Always works, so it’s the reliable fallback if a
        connected provider is failing.
      </p>
      {anyDefault && (
        <div className="providercard__actions">
          <Button onClick={useOffline} disabled={busy}>
            Use offline (make default)
          </Button>
        </div>
      )}
    </div>
  );
}
