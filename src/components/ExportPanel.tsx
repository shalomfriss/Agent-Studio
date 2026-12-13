// Reusable export panel: pick a format, preview the generated artifact, then
// copy it or save it to a file. Used by the agent and skill editors.

import { useState } from "react";
import { save } from "@tauri-apps/plugin-dialog";
import { api, toAppError } from "../lib/api";
import { useToast } from "../lib/toast";
import { Button } from "./ui/controls";
import type { ExportResult } from "../lib/types";

export interface ExportFormat {
  format: string;
  label: string;
  hint?: string;
}

export function ExportPanel({ id, formats, blurb }: { id: string; formats: ExportFormat[]; blurb: string }) {
  const toast = useToast();
  const [active, setActive] = useState<string | null>(null);
  const [result, setResult] = useState<ExportResult | null>(null);
  const [busy, setBusy] = useState(false);

  async function generate(format: string) {
    setBusy(true);
    try {
      const r = await api.exportResource(id, format);
      setResult(r);
      setActive(format);
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setBusy(false);
    }
  }

  async function saveToFile() {
    if (!result) return;
    try {
      const path = await save({ defaultPath: result.filename });
      if (!path) return; // user cancelled
      await api.saveTextFile(path, result.content);
      toast.success(`Saved ${result.filename}`);
    } catch (e) {
      toast.error(toAppError(e).message);
    }
  }

  async function copy() {
    if (!result) return;
    try {
      await navigator.clipboard.writeText(result.content);
      toast.success("Copied to clipboard");
    } catch {
      toast.error("Clipboard unavailable");
    }
  }

  return (
    <div className="form">
      <h2 className="form__title">Export</h2>
      <p className="form__hint">{blurb}</p>

      <div className="chiprow">
        {formats.map((f) => (
          <Button
            key={f.format}
            variant={active === f.format ? "primary" : "default"}
            disabled={busy}
            title={f.hint}
            onClick={() => generate(f.format)}
          >
            {f.label}
          </Button>
        ))}
      </div>

      {result && (
        <div className="export">
          <div className="export__bar">
            <span className="export__file mono">{result.filename}</span>
            <div className="export__actions">
              <Button onClick={copy}>Copy</Button>
              <Button variant="primary" onClick={saveToFile}>Save to file…</Button>
            </div>
          </div>
          <pre className="codeblock mono export__preview">{result.content}</pre>
        </div>
      )}
      {!result && !busy && <p className="form__hint">Choose a format to generate a preview.</p>}
      {busy && <p className="form__hint">Generating…</p>}
    </div>
  );
}
