// MCP server editor (issue #1). Register an MCP server by transport: a local
// stdio command, or a remote HTTP/SSE URL. Tools are discovered from the server
// at run time; this registers the connection + its enabled state.

import { useState } from "react";
import { useParams } from "react-router-dom";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { Field, TextInput, Select } from "../components/ui/controls";
import { useDraft } from "../lib/useDraft";
import type { McpBody } from "../lib/types";
import { StringList } from "./editorUtils";

const SECTIONS: SectionDef[] = [
  { id: "general", label: "General", paths: ["/name", "/slug", "/description", "/transport", "/enabled"] },
  { id: "connection", label: "Connection", paths: ["/command", "/args", "/url", "/env"] },
];

export function McpEditor() {
  const { id } = useParams();
  const ctrl = useDraft(id);
  const [active, setActive] = useState("general");
  const body = ctrl.body as unknown as McpBody;
  const set = (patch: Partial<McpBody>) => ctrl.setBody({ ...(ctrl.body as any), ...patch });
  const err = (p: string) => ctrl.errorByPath[p];
  const transport = body.transport ?? "stdio";

  return (
    <EditorShell
      ctrl={ctrl}
      kindLabel="MCP server"
      sections={SECTIONS}
      active={active}
      onActive={setActive}
      backTo="/mcp"
      inspector={
        <div className="composition">
          <h3 className="composition__title">MCP SERVER</h3>
          <div className="composition__row">
            <span className="composition__key">Transport</span>
            <span className="composition__val">{transport}</span>
          </div>
          <div className="composition__row">
            <span className="composition__key">Enabled</span>
            <span className="composition__val">{body.enabled ? "Yes" : "No"}</span>
          </div>
          <p className="panel__hint">Tool definitions are discovered from the server at run time.</p>
        </div>
      }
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
          <Field label="Transport" help="stdio launches a local process; http/sse connect to a remote server.">
            <Select value={transport} onChange={(e) => set({ transport: e.target.value as any })}>
              <option value="stdio">stdio (local process)</option>
              <option value="http">http</option>
              <option value="sse">sse</option>
            </Select>
          </Field>
          <label className="toggle">
            <input type="checkbox" checked={!!body.enabled} onChange={(e) => set({ enabled: e.target.checked })} /> Enabled
          </label>
        </div>
      )}

      {active === "connection" && (
        <div className="form">
          <h2 className="form__title">Connection</h2>
          {transport === "stdio" ? (
            <>
              <Field label="Command" required error={err("/command")} help="Executable to launch, e.g. npx or a binary path.">
                <TextInput className="input mono" value={body.command ?? ""} placeholder="npx" onChange={(e) => set({ command: e.target.value })} />
              </Field>
              <Field label="Arguments">
                <StringList values={body.args ?? []} onChange={(args) => set({ args })} placeholder="-y @modelcontextprotocol/server-…" ariaLabel="Add argument" />
              </Field>
            </>
          ) : (
            <Field label="Server URL" required error={err("/url")}>
              <TextInput className="input mono" value={body.url ?? ""} placeholder="https://…" onChange={(e) => set({ url: e.target.value })} />
            </Field>
          )}
          <Field label="Environment" help="Names of secrets (keychain) to pass as env vars; values stay in the keychain.">
            <StringList values={body.env ?? []} onChange={(env) => set({ env })} placeholder="e.g. GITHUB_TOKEN" ariaLabel="Add env var" />
          </Field>
        </div>
      )}
    </EditorShell>
  );
}
