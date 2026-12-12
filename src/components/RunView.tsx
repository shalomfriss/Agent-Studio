// Run inspector (spec §9): execution trace, run budget and final output. Used
// live in the Playground and for historical runs under Executions. The trace
// shows only observable events (model requests, tool actions, evaluations) — it
// never depends on private model reasoning.

import { useState } from "react";
import type { RunController } from "../lib/useRun";
import type { JsonObject, RunEventDto, Usage } from "../lib/types";
import { Badge, Button, TextInput } from "./ui/controls";
import { api, toAppError } from "../lib/api";
import { useToast } from "../lib/toast";

export function RunView({
  ctrl,
  onReplay,
}: {
  ctrl: RunController;
  onReplay?: () => void;
}) {
  const { detail, events, cancel, isTerminal } = ctrl;
  const [allOpen, setAllOpen] = useState(false);

  if (ctrl.loading && !detail) return <div className="runview__empty">Loading run…</div>;
  if (ctrl.error) return <div className="runview__empty field__error">{ctrl.error}</div>;
  if (!detail) return <div className="runview__empty">No run.</div>;

  // Streamed deltas are folded into a live preview, not listed one-per-card.
  const streamText = events
    .filter((e) => e.kind === "model.delta")
    .map((e) => String((e.payload as JsonObject).text ?? ""))
    .join("");
  const traceEvents = events.filter((e) => e.kind !== "model.delta");

  // Pending approval (run suspended): find the latest request awaiting a decision.
  const pendingApproval =
    detail.status === "awaiting_approval"
      ? [...events]
          .reverse()
          .find((e) => e.kind === "approval.requested" && (e.payload as JsonObject).approvalId && !(e.payload as JsonObject).status)
      : undefined;

  return (
    <div className="runview">
      <div className="runview__head">
        <div className="runview__status">
          <StatusDot status={detail.status} />
          <span className="runview__statuslabel">{statusLabel(detail.status)}</span>
        </div>
        <div className="runview__controls">
          {!isTerminal && (
            <Button variant="danger" onClick={() => void cancel()}>
              Cancel
            </Button>
          )}
          {isTerminal && onReplay && (
            <Button onClick={onReplay}>Replay</Button>
          )}
        </div>
      </div>

      {pendingApproval && (
        <ApprovalCard payload={pendingApproval.payload as JsonObject} />
      )}

      <div className="runview__cols">
        <div className="runview__main">
          {streamText && (
            <div className="streambox">
              <span className="streambox__label">{isTerminal ? "Model output (streamed)" : "Streaming…"}</span>
              <span className="mono">{streamText}</span>
            </div>
          )}
          <div className="runview__tracehead">
            <h3 className="runview__h">Execution trace</h3>
            {traceEvents.length > 0 && (
              <button className="link" onClick={() => setAllOpen((v) => !v)}>
                {allOpen ? "Collapse all" : "Expand all"}
              </button>
            )}
          </div>
          <ol className="trace">
            {traceEvents.map((ev) => (
              <TraceCard key={ev.seq} ev={ev} forceOpen={allOpen} />
            ))}
            {traceEvents.length === 0 && <li className="trace__empty">Waiting for events…</li>}
          </ol>

          {detail.output != null && (
            <div className="outputblock">
              <h3 className="runview__h">Final output (from the model) · JSON</h3>
              <pre className="codeblock mono">{JSON.stringify(detail.output, null, 2)}</pre>
            </div>
          )}
          {detail.error != null && (
            <div className="outputblock">
              <h3 className="runview__h">Terminal error</h3>
              <pre className="codeblock codeblock--error mono">
                {JSON.stringify(detail.error, null, 2)}
              </pre>
            </div>
          )}
        </div>

        <aside className="runview__side">
          {detail.usage && <BudgetPanel usage={detail.usage} />}
        </aside>
      </div>
    </div>
  );
}

function ApprovalCard({ payload }: { payload: JsonObject }) {
  const toast = useToast();
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const approvalId = String(payload.approvalId);

  async function decide(approve: boolean) {
    setBusy(true);
    try {
      await api.decideApproval(approvalId, approve, reason || undefined);
      toast.success(approve ? "Approved" : "Denied");
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="approval">
      <div className="approval__head">
        <Badge tone="warning">Approval required</Badge>
        <span className="approval__tool mono">
          {String(payload.toolId)} · {String(payload.operation)}
        </span>
      </div>
      <p className="approval__desc">
        The agent proposes a protected action. Review the (redacted) arguments and approve or deny.
        No execution happens before authorization.
      </p>
      <pre className="codeblock mono">{JSON.stringify(payload.args ?? {}, null, 2)}</pre>
      <div className="approval__controls">
        <TextInput
          placeholder="Reason (optional)"
          value={reason}
          onChange={(e) => setReason(e.target.value)}
          aria-label="Decision reason"
        />
        <Button variant="primary" disabled={busy} onClick={() => decide(true)}>
          Approve
        </Button>
        <Button variant="danger" disabled={busy} onClick={() => decide(false)}>
          Deny
        </Button>
      </div>
    </div>
  );
}

function BudgetPanel({ usage }: { usage: Usage }) {
  return (
    <div className="budget">
      <h3 className="budget__title">RUN BUDGET</h3>
      <BudgetRow label="Turns" value={usage.turns} max={usage.maxTurns} />
      <BudgetRow label="Tool calls" value={usage.toolCalls} max={usage.maxToolCalls} />
      <BudgetRow label="Input tokens" value={usage.inputTokens} max={usage.maxInputTokens} />
      <BudgetRow label="Output tokens" value={usage.outputTokens} max={usage.maxOutputTokens} />
      <BudgetRow
        label="Elapsed"
        value={Math.round(usage.elapsedMs)}
        max={usage.timeoutMs}
        unit="ms"
      />
    </div>
  );
}

function BudgetRow({ label, value, max, unit }: { label: string; value: number; max: number; unit?: string }) {
  const pct = max > 0 ? Math.min(100, (value / max) * 100) : 0;
  const over = value > max;
  return (
    <div className="budget__row">
      <div className="budget__labelrow">
        <span className="budget__label">{label}</span>
        <span className={`budget__value mono${over ? " budget__value--over" : ""}`}>
          {value.toLocaleString()} / {max.toLocaleString()}
          {unit ? ` ${unit}` : ""}
        </span>
      </div>
      <div className="budget__bar">
        <div className={`budget__fill${over ? " budget__fill--over" : ""}`} style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}

function TraceCard({ ev, forceOpen }: { ev: RunEventDto; forceOpen: boolean }) {
  const [open, setOpen] = useState(false);
  const show = open || forceOpen;
  const { title, detail, tone, preview } = describe(ev);
  return (
    <li className="trace__item">
      <span className={`trace__dot trace__dot--${tone}`} />
      <div className="trace__body">
        <button className="trace__header" onClick={() => setOpen((o) => !o)} aria-expanded={show}>
          <span className="trace__seq mono">{String(ev.seq).padStart(2, "0")}</span>
          <span className="trace__title">{title}</span>
          <span className="trace__detail">{detail}</span>
          <span className="trace__at mono">{timeOf(ev.at)}</span>
        </button>
        {preview && !show && <div className="trace__preview mono">{preview}</div>}
        {show && <pre className="trace__payload mono">{JSON.stringify(ev.payload, null, 2)}</pre>}
      </div>
    </li>
  );
}

type Tone = "accent" | "success" | "warning" | "danger" | "muted";

/** Short one-line JSON/text preview shown under a trace row without expanding. */
function compact(v: unknown, max = 160): string {
  if (v == null) return "";
  const s = typeof v === "string" ? v : JSON.stringify(v);
  const oneLine = s.replace(/\s+/g, " ").trim();
  return oneLine.length > max ? oneLine.slice(0, max) + "…" : oneLine;
}

function timeOf(at: string): string {
  const d = new Date(at);
  return Number.isNaN(d.getTime()) ? "" : d.toLocaleTimeString(undefined, { hour12: false });
}

function describe(ev: RunEventDto): { title: string; detail: string; tone: Tone; preview?: string } {
  const p = ev.payload as JsonObject;
  switch (ev.kind) {
    case "run.started":
      return { title: "Run started", detail: `${p.name ?? "Agent"} resolved`, tone: "success" };
    case "context.assembled": {
      const skills = Array.isArray(p.skills) ? (p.skills as unknown[]) : [];
      return {
        title: "Context assembled",
        detail: `${skills.length} skill(s) · ${p.knowledgeChunks ?? 0} chunk(s) · ${p.instructionChars ?? 0} chars`,
        tone: "muted",
        preview: skills.length ? `skills: ${compact(skills)}` : undefined,
      };
    }
    case "model.request":
      return {
        title: `Model request · turn ${p.turn ?? "?"}`,
        detail: p.repairing ? "Repair turn (output was invalid)" : "Prompt sent to the model",
        tone: "accent",
      };
    case "tool.requested":
      return {
        title: "Tool requested",
        detail: String(p.toolId ?? ""),
        tone: "accent",
        preview: `args: ${compact(p.args)}`,
      };
    case "tool.completed":
      return p.error
        ? { title: "Tool failed", detail: `${p.toolId ?? ""} — ${errText(p.error)}`, tone: "danger", preview: compact(p.error) }
        : {
            title: "Tool completed",
            detail: `${p.toolId ?? ""} · ${p.ms ?? 0} ms`,
            tone: "success",
            preview: `result: ${compact(p.result)}`,
          };
    case "model.delta":
      return { title: "Model delta", detail: "streaming", tone: "muted", preview: compact(p.text) };
    case "model.completed": {
      const u = (p.usage as JsonObject) ?? {};
      const text = String(p.text ?? "");
      return {
        title: "Model response",
        detail: `${u.inputTokens ?? 0}→${u.outputTokens ?? 0} tok`,
        tone: "accent",
        preview: text && text !== "Model response" ? text : undefined,
      };
    }
    case "approval.requested":
      return p.status === "expired"
        ? { title: "Approval expired", detail: "", tone: "warning" }
        : {
            title: "Approval requested",
            detail: `${p.toolId ?? ""} · ${p.operation ?? ""}`,
            tone: "warning",
            preview: `args: ${compact(p.args)}`,
          };
    case "eval.completed": {
      const name = String(p.evaluator ?? "evaluator");
      const kind = p.evaluatorType ? ` (${p.evaluatorType})` : "";
      const score = p.score != null ? ` · score ${p.score}` : "";
      return p.pass
        ? { title: `Evaluation: ${name}${kind}`, detail: `pass${score}`, tone: "success", preview: p.feedback ? compact(p.feedback) : undefined }
        : { title: `Evaluation: ${name}${kind}`, detail: `fail${score}`, tone: "warning", preview: compact(p.feedback ?? "repairing") };
    }
    case "run.status":
      return { title: `Run ${p.status}`, detail: p.error ? errText(p.error) : "", tone: toneForStatus(String(p.status)) };
    case "workflow.started":
      return { title: "Workflow started", detail: String(p.name ?? ""), tone: "success" };
    case "workflow.status":
      return { title: `Workflow ${p.status}`, detail: "", tone: toneForStatus(String(p.status)) };
    case "node.started":
      return { title: "Node started", detail: `${p.label ?? p.nodeId} · ${p.type}`, tone: "accent" };
    case "node.completed":
      return { title: "Node completed", detail: String(p.nodeId ?? ""), tone: "success" };
    case "node.skipped":
      return { title: "Node skipped", detail: String(p.nodeId ?? ""), tone: "warning" };
    case "node.failed":
      return { title: "Node failed", detail: errText(p.error), tone: "danger" };
    default:
      return { title: ev.kind, detail: "", tone: "muted" };
  }
}

function errText(err: unknown): string {
  if (err && typeof err === "object" && "message" in err) return String((err as any).message);
  return String(err);
}

function statusLabel(s: string): string {
  return s.replace("_", " ").replace(/\b\w/g, (c) => c.toUpperCase());
}

function toneForStatus(s: string): Tone {
  if (s === "succeeded") return "success";
  if (s === "running" || s === "queued") return "accent";
  if (s === "timed_out" || s === "canceled") return "warning";
  return "danger";
}

function StatusDot({ status }: { status: string }) {
  const tone = toneForStatus(status);
  return (
    <Badge tone={tone === "accent" ? "accent" : tone === "success" ? "success" : tone === "warning" ? "warning" : "danger"}>
      {statusLabel(status)}
    </Badge>
  );
}
