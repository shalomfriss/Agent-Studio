// Skill registry & editor (spec §5). A skill is a reusable instruction package:
// Markdown instructions + manifest (metadata, dependencies, required tools) +
// resources. Manifest and resources are stored separately from the Markdown.

import { useState } from "react";
import { useParams } from "react-router-dom";
import { EditorShell, SectionDef } from "../components/EditorShell";
import { ExportPanel } from "../components/ExportPanel";
import { Field, TextInput, TextArea, Select, Button } from "../components/ui/controls";
import { FileDropzone } from "../components/ui/FileDropzone";
import { useDraft } from "../lib/useDraft";
import { api, toAppError } from "../lib/api";
import { useToast } from "../lib/toast";
import type { SkillBody, SkillResource } from "../lib/types";
import { StringList } from "./editorUtils";

const SECTIONS: SectionDef[] = [
  { id: "instructions", label: "Instructions", paths: ["/instructions"] },
  { id: "manifest", label: "Manifest", paths: ["/name", "/slug", "/description", "/activation", "/tags", "/requiredTools"] },
  { id: "resources", label: "Resources", paths: ["/resources"] },
  { id: "tests", label: "Tests", paths: [] },
  { id: "export", label: "Export", paths: [] },
];

export function SkillEditor() {
  const { id } = useParams();
  const ctrl = useDraft(id);
  const [active, setActive] = useState("instructions");
  const body = ctrl.body as unknown as SkillBody;
  const set = (patch: Partial<SkillBody>) => ctrl.setBody({ ...(ctrl.body as any), ...patch });
  const err = (p: string) => ctrl.errorByPath[p];

  return (
    <EditorShell
      ctrl={ctrl}
      kindLabel="Skill"
      sections={SECTIONS}
      active={active}
      onActive={setActive}
      backTo="/skills"
      inspector={<Manifest body={body} />}
    >
      {active === "instructions" && (
        <div className="form">
          <h2 className="form__title">Instructions (SKILL.md)</h2>
          <Field label="Markdown instructions" required error={err("/instructions")}>
            <TextArea
              rows={18}
              className="input input--area mono"
              value={body.instructions ?? ""}
              onChange={(e) => set({ instructions: e.target.value })}
            />
          </Field>
        </div>
      )}

      {active === "manifest" && (
        <div className="form">
          <h2 className="form__title">Manifest</h2>
          <Field label="Name" required error={err("/name")}>
            <TextInput value={body.name ?? ""} onChange={(e) => set({ name: e.target.value })} />
          </Field>
          <Field label="Slug">
            <TextInput value={body.slug ?? ""} onChange={(e) => set({ slug: e.target.value })} />
          </Field>
          <Field label="Description">
            <TextInput value={body.description ?? ""} onChange={(e) => set({ description: e.target.value })} />
          </Field>
          <Field label="Activation" help="Always-load at init, or expose a catalog entry for on-demand loading.">
            <Select value={body.activation ?? "on_demand"} onChange={(e) => set({ activation: e.target.value as any })}>
              <option value="on_demand">On demand</option>
              <option value="always">Always</option>
            </Select>
          </Field>
          <Field label="Required tools" help="Capability requirements. Skills cannot grant tools themselves.">
            <StringList
              values={body.requiredTools ?? []}
              onChange={(requiredTools) => set({ requiredTools })}
              placeholder="tool id"
            />
          </Field>
          <Field label="Tags">
            <StringList values={body.tags ?? []} onChange={(tags) => set({ tags })} placeholder="Add tag…" />
          </Field>
        </div>
      )}

      {active === "resources" && <Resources body={body} set={set} />}

      {active === "tests" && (
        <div className="form">
          <h2 className="form__title">Tests</h2>
          <p className="form__hint">
            Fixtures that verify activation and expected behavior run with the harness in Milestone 2.
          </p>
        </div>
      )}

      {active === "export" && id && (
        <ExportPanel
          id={id}
          blurb="Export this skill as a portable SKILL.md (YAML frontmatter + instructions) or its raw JSON definition."
          formats={[
            { format: "skill_md", label: "SKILL.md", hint: "Markdown + frontmatter" },
            { format: "json", label: "JSON", hint: "Raw definition" },
          ]}
        />
      )}
    </EditorShell>
  );
}

function Resources({ body, set }: { body: SkillBody; set: (patch: Partial<SkillBody>) => void }) {
  const toast = useToast();
  const [uploading, setUploading] = useState(false);
  const [preview, setPreview] = useState<{ name: string; text: string } | null>(null);
  const resources = body.resources ?? [];

  async function onFiles(files: File[]) {
    setUploading(true);
    try {
      const added: SkillResource[] = [];
      for (const file of files) {
        const buf = new Uint8Array(await file.arrayBuffer());
        const meta = await api.createArtifact(file.name, file.type || "application/octet-stream", buf);
        added.push({ artifactId: meta.id, path: meta.name, name: meta.name, mimeType: meta.mimeType, size: meta.size });
      }
      set({ resources: [...resources, ...added] });
      toast.success(`Attached ${added.length} file${added.length === 1 ? "" : "s"}`);
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setUploading(false);
    }
  }

  async function remove(i: number) {
    const r = resources[i];
    try {
      if (r.artifactId) await api.deleteArtifact(r.artifactId);
    } catch {
      /* best-effort; still detach from the skill */
    }
    set({ resources: resources.filter((_, j) => j !== i) });
  }

  async function showPreview(r: SkillResource) {
    try {
      const text = await api.getArtifactText(r.artifactId);
      setPreview({ name: r.name ?? r.path, text: text.slice(0, 20000) });
    } catch (e) {
      toast.error(toAppError(e).message);
    }
  }

  return (
    <div className="form">
      <h2 className="form__title">Resources</h2>
      <p className="form__hint">
        Bundled files (examples, templates, schemas) used by this skill. Stored separately from the Markdown and
        resolved by id or safe relative path. Imported files are untrusted data — they never execute.
      </p>

      <FileDropzone onFiles={onFiles} disabled={uploading} hint="Up to 8 MB per file" />

      <div className="reflist" style={{ marginTop: "var(--sp-3)" }}>
        {resources.map((r, i) => (
          <div key={r.artifactId || i} className="refrow">
            <div className="refrow__main">
              <span className="refrow__name mono">{r.path}</span>
              <span className="refrow__ver">
                {(r.mimeType ?? "file")} · {formatSize(r.size)}
              </span>
            </div>
            <button className="link" onClick={() => showPreview(r)}>
              Preview
            </button>
            <button className="link link--danger" onClick={() => remove(i)}>
              Remove
            </button>
          </div>
        ))}
        {resources.length === 0 && <div className="reflist__empty">No resources attached.</div>}
      </div>

      {preview && (
        <div className="outputblock">
          <div className="runview__head">
            <h3 className="runview__h">{preview.name}</h3>
            <Button variant="ghost" onClick={() => setPreview(null)}>
              Close
            </Button>
          </div>
          <pre className="codeblock mono">{preview.text}</pre>
        </div>
      )}
    </div>
  );
}

function formatSize(bytes?: number): string {
  if (!bytes) return "—";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

function Manifest({ body }: { body: SkillBody }) {
  const rows: [string, string][] = [
    ["Activation", body.activation === "always" ? "Always" : "On demand"],
    ["Dependencies", `${body.dependencies?.length ?? 0}`],
    ["Required tools", `${body.requiredTools?.length ?? 0}`],
    ["Resources", `${body.resources?.length ?? 0} files`],
  ];
  return (
    <div className="composition">
      <h3 className="composition__title">SKILL MANIFEST</h3>
      {rows.map(([k, v]) => (
        <div key={k} className="composition__row">
          <span className="composition__key">{k}</span>
          <span className="composition__val">{v}</span>
        </div>
      ))}
    </div>
  );
}
