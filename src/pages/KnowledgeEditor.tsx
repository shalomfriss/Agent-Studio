// Knowledge source editor (spec §6 "Context sources"). A reusable corpus of
// source text that agents attach via context sources; the harness chunks and
// retrieves it into the run context (as untrusted data, never instructions).

import { useState } from "react";
import { useParams } from "react-router-dom";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { Field, TextInput, TextArea } from "../components/ui/controls";
import { useDraft } from "../lib/useDraft";
import type { KnowledgeBody } from "../lib/types";
import { StringList } from "./editorUtils";

const SECTIONS: SectionDef[] = [
  { id: "general", label: "General", paths: ["/name", "/slug", "/description", "/tags"] },
  { id: "content", label: "Content", paths: ["/content"] },
];

export function KnowledgeEditor() {
  const { id } = useParams();
  const ctrl = useDraft(id);
  const [active, setActive] = useState("general");
  const body = ctrl.body as unknown as KnowledgeBody;
  const set = (patch: Partial<KnowledgeBody>) => ctrl.setBody({ ...(ctrl.body as any), ...patch });
  const err = (p: string) => ctrl.errorByPath[p];

  const chunks = (body.content ?? "").split("\n\n").filter((p) => p.trim()).length;

  return (
    <EditorShell
      ctrl={ctrl}
      kindLabel="Knowledge source"
      sections={SECTIONS}
      active={active}
      onActive={setActive}
      backTo="/knowledge"
      inspector={
        <div className="composition">
          <h3 className="composition__title">KNOWLEDGE</h3>
          <div className="composition__row">
            <span className="composition__key">Chunks</span>
            <span className="composition__val">{chunks}</span>
          </div>
          <div className="composition__row">
            <span className="composition__key">Characters</span>
            <span className="composition__val">{(body.content ?? "").length.toLocaleString()}</span>
          </div>
          <p className="panel__hint">Paragraphs (blank-line separated) are the retrieval chunks.</p>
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
          <Field label="Tags">
            <StringList values={body.tags ?? []} onChange={(tags) => set({ tags })} placeholder="Add tag…" />
          </Field>
        </div>
      )}
      {active === "content" && (
        <div className="form">
          <h2 className="form__title">Content</h2>
          <Field label="Source text" help="Separate passages with a blank line; each paragraph is one retrieval chunk.">
            <TextArea
              rows={20}
              value={body.content ?? ""}
              onChange={(e) => set({ content: e.target.value })}
            />
          </Field>
        </div>
      )}
    </EditorShell>
  );
}
