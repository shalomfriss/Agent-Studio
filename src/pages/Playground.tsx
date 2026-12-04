// Playground (spec §9): run a configuration against the fake model + local tools
// and watch the trace stream. Runs the current body as a clearly-marked
// ephemeral snapshot; it never implicitly publishes.

import { useEffect, useMemo, useState } from "react";
import { useParams, useNavigate } from "react-router-dom";
import { api, toAppError } from "../lib/api";
import type { DraftResource, JsonObject, JsonValue } from "../lib/types";
import { useRun } from "../lib/useRun";
import { RunView } from "../components/RunView";
import { JsonEditor } from "../components/ui/JsonEditor";
import { Button } from "../components/ui/controls";
import { useToast } from "../lib/toast";

export function Playground() {
  const { id } = useParams();
  const navigate = useNavigate();
  const toast = useToast();
  const [agent, setAgent] = useState<DraftResource | null>(null);
  const [input, setInput] = useState<JsonValue>({});
  const [runId, setRunId] = useState<string | null>(null);
  const [starting, setStarting] = useState(false);
  const ctrl = useRun(runId);

  useEffect(() => {
    if (!id) return;
    api
      .getResource(id)
      .then((a) => {
        setAgent(a);
        setInput(sampleFromSchema((a.body as any).inputSchema ?? {}));
      })
      .catch((e) => toast.error(toAppError(e).message));
  }, [id, toast]);

  const ephemeral = agent?.hasDraft ?? false;

  async function run() {
    if (!id) return;
    setStarting(true);
    try {
      const { runId: newId } = await api.startRun(id, input);
      setRunId(newId);
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setStarting(false);
    }
  }

  async function replay() {
    if (!runId) return;
    try {
      const { runId: newId } = await api.replayRun(runId);
      setRunId(newId);
    } catch (e) {
      toast.error(toAppError(e).message);
    }
  }

  const title = useMemo(() => (agent?.body.name as string) || "Agent", [agent]);

  return (
    <div className="editor">
      <div className="editor__header">
        <div className="editor__titleblock">
          <button className="editor__back" onClick={() => navigate(`/agents/${id}`)} aria-label="Back to editor">
            ←
          </button>
          <div>
            <h1 className="editor__title">Playground · {title}</h1>
            <div className="editor__subtitle">
              <span className="editor__kind">Test run</span>
              {ephemeral && <span className="badge badge--warning">Ephemeral draft snapshot</span>}
            </div>
          </div>
        </div>
      </div>

      <div className="editor__body">
        <section className="playground__input">
          <h3 className="runview__h">Input · JSON</h3>
          <JsonEditor value={input} onChange={setInput} rows={10} ariaLabel="Run input JSON" />
          <Button variant="primary" onClick={run} disabled={starting}>
            {starting ? "Starting…" : "Run test"}
          </Button>
          <p className="form__hint">
            Runs against the deterministic fake model and local tools. No credentials required.
          </p>
        </section>

        <section className="playground__run">
          {runId ? (
            <RunView ctrl={ctrl} onReplay={replay} />
          ) : (
            <div className="runview__empty">Enter input and run to see the execution trace.</div>
          )}
        </section>
      </div>
    </div>
  );
}

/** Minimal instance generator so the input box is pre-filled usefully. */
function sampleFromSchema(schema: JsonValue): JsonValue {
  if (!schema || typeof schema !== "object" || Array.isArray(schema)) return {};
  const s = schema as JsonObject;
  switch (s.type) {
    case "object": {
      const out: JsonObject = {};
      const props = (s.properties as JsonObject) ?? {};
      const required = (s.required as string[]) ?? Object.keys(props);
      for (const key of required) {
        if (props[key]) out[key] = sampleFromSchema(props[key]);
      }
      return out;
    }
    case "array":
      return s.items ? [sampleFromSchema(s.items)] : [];
    case "string":
      return "doc_123";
    case "integer":
    case "number":
      return 0;
    case "boolean":
      return false;
    default:
      return "";
  }
}
