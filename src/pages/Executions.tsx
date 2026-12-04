// Execution history (spec §2 /executions): search run history, review traces.

import { useEffect, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { api, toAppError } from "../lib/api";
import type { RunSummary } from "../lib/types";
import { Badge } from "../components/ui/controls";
import { useRun } from "../lib/useRun";
import { RunView } from "../components/RunView";
import { useToast } from "../lib/toast";

export function Executions() {
  const [runs, setRuns] = useState<RunSummary[]>([]);
  const [loading, setLoading] = useState(true);
  const navigate = useNavigate();
  const toast = useToast();

  useEffect(() => {
    api
      .listRuns()
      .then(setRuns)
      .catch((e) => toast.error(toAppError(e).message))
      .finally(() => setLoading(false));
  }, [toast]);

  return (
    <div className="page">
      <div className="page__head">
        <h1 className="page__title">Executions</h1>
      </div>
      {loading ? (
        <div className="list__empty">Loading…</div>
      ) : runs.length === 0 ? (
        <div className="list__empty">No runs yet. Open an agent and use Test to run one.</div>
      ) : (
        <table className="list">
          <thead>
            <tr>
              <th>Run</th>
              <th>Status</th>
              <th>Started</th>
              <th>Run ID</th>
            </tr>
          </thead>
          <tbody>
            {runs.map((r) => (
              <tr
                key={r.id}
                className="list__row"
                tabIndex={0}
                onClick={() => navigate(`/executions/${r.id}`)}
                onKeyDown={(e) => e.key === "Enter" && navigate(`/executions/${r.id}`)}
              >
                <td className="list__name">{r.name}</td>
                <td>
                  <Badge tone={toneFor(r.status)}>{label(r.status)}</Badge>
                </td>
                <td className="list__muted">{new Date(r.createdAt).toLocaleString()}</td>
                <td className="list__slug mono">{r.id}</td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

export function ExecutionDetail() {
  const { runId } = useParams();
  const navigate = useNavigate();
  const ctrl = useRun(runId ?? null);

  async function replay() {
    if (!runId) return;
    const { runId: newId } = await api.replayRun(runId);
    navigate(`/executions/${newId}`);
  }

  return (
    <div className="page">
      <div className="page__head">
        <button className="editor__back" onClick={() => navigate("/executions")} aria-label="Back to executions">
          ←
        </button>
        <h1 className="page__title">Run trace</h1>
      </div>
      <RunView ctrl={ctrl} onReplay={replay} />
    </div>
  );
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
