// Three-zone editor layout (spec §3): section rail, configuration sections, and
// a contextual summary/inspector rail. Hosts save status, Save draft, Test and
// Publish. Editing is declarative, not chat-driven.

import { ReactNode, useEffect } from "react";
import { useNavigate } from "react-router-dom";
import { Button, StatusBadge } from "./ui/controls";
import type { DraftController } from "../lib/useDraft";
import { useToast } from "../lib/toast";

export interface SectionDef {
  id: string;
  label: string;
  /** path prefixes owned by this section, used to surface error dots. */
  paths: string[];
}

export function EditorShell({
  ctrl,
  kindLabel,
  sections,
  active,
  onActive,
  inspector,
  children,
  backTo,
  onTest,
  fullBleed,
}: {
  ctrl: DraftController;
  kindLabel: string;
  sections: SectionDef[];
  active: string;
  onActive: (id: string) => void;
  inspector: ReactNode;
  children: ReactNode;
  backTo: string;
  /** When provided, enables the Test button (agents open the Playground). */
  onTest?: () => void;
  /** Full-width pane with no padding and no inspector (e.g. a canvas). */
  fullBleed?: boolean;
}) {
  const toast = useToast();
  const navigate = useNavigate();
  const name = (ctrl.body.name as string) || "Untitled";

  // Cmd/Ctrl+S saves the draft (spec §2 keyboard).
  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void ctrl.saveNow().then((ok) => ok && toast.success("Draft saved"));
      }
    }
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [ctrl, toast]);

  async function handlePublish() {
    const ok = await ctrl.publish();
    if (ok) toast.success(`Published ${name}`);
    else toast.error("Publish blocked — see validation errors");
  }

  async function handleSave() {
    const ok = await ctrl.saveNow();
    if (ok) toast.success("Draft saved");
    else toast.error("Could not save draft");
  }

  const sectionHasError = (s: SectionDef) =>
    ctrl.issues.some(
      (i) => i.severity === "error" && s.paths.some((p) => i.path === p || i.path.startsWith(p + "/"))
    );

  if (ctrl.loading) return <div className="editor__loading">Loading…</div>;
  if (ctrl.loadError)
    return (
      <div className="editor__loading">
        <p className="field__error">{ctrl.loadError.message}</p>
        <Button onClick={() => navigate(backTo)}>← Back</Button>
      </div>
    );

  return (
    <div className="editor">
      <div className="editor__header">
        <div className="editor__titleblock">
          <button className="editor__back" onClick={() => navigate(backTo)} aria-label="Back to list">
            ←
          </button>
          <div>
            <h1 className="editor__title">{name}</h1>
            <div className="editor__subtitle">
              <span className="editor__kind">{kindLabel}</span>
              {ctrl.draft && (
                <StatusBadge status={ctrl.draft.status} hasDraft={ctrl.saveState.kind !== "clean" || ctrl.draft.hasDraft} />
              )}
              {ctrl.draft?.latestVersion && (
                <span className="editor__ver">v{ctrl.draft.latestVersion}</span>
              )}
            </div>
          </div>
        </div>
        <div className="editor__actions">
          <SaveStatus ctrl={ctrl} />
          <Button onClick={handleSave}>Save draft</Button>
          <Button
            variant="ghost"
            onClick={onTest}
            disabled={!onTest}
            title={onTest ? "Open in Playground" : "Only agents can be tested"}
          >
            Test
          </Button>
          <Button variant="primary" onClick={handlePublish} disabled={ctrl.publishing}>
            {ctrl.publishing ? "Publishing…" : "Publish"}
          </Button>
        </div>
      </div>

      <div className="editor__body">
        <nav className="sectionrail" aria-label="Editor sections">
          {sections.map((s) => (
            <button
              key={s.id}
              className={`sectionrail__item${active === s.id ? " is-active" : ""}`}
              onClick={() => onActive(s.id)}
            >
              <span>{s.label}</span>
              {sectionHasError(s) && <span className="sectionrail__dot" aria-label="has errors" />}
            </button>
          ))}
        </nav>

        <section className={`editor__pane${fullBleed ? " editor__pane--bleed" : ""}`}>{children}</section>

        {!fullBleed && (
          <aside className="inspector" aria-label="Composition summary">
            {inspector}
          </aside>
        )}
      </div>
    </div>
  );
}

function SaveStatus({ ctrl }: { ctrl: DraftController }) {
  const s = ctrl.saveState;
  let text = "";
  let tone = "muted";
  switch (s.kind) {
    case "clean":
      text = ctrl.revision > 0 ? "Saved" : "Not saved";
      break;
    case "dirty":
      text = "Unsaved changes";
      tone = "warn";
      break;
    case "saving":
      text = "Saving…";
      break;
    case "saved":
      text = `Saved ${s.at}`;
      tone = "ok";
      break;
    case "conflict":
      text = "Conflict — reload";
      tone = "err";
      break;
    case "error":
      text = s.message;
      tone = "err";
      break;
  }
  return (
    <span className={`savestatus savestatus--${tone}`} aria-live="polite">
      {text}
    </span>
  );
}
