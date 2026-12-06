// Draft editing state machine shared by every resource editor.
//
// Behavior per spec §3 "Editor behavior":
//  - Local form store; navigate sections without losing input.
//  - Autosave only AFTER an explicit initial save, debounced, with visible status.
//  - Concurrent edits return a conflict (409) and preserve local input.
//  - Validation errors surface beside fields and in section indicators.

import { useCallback, useEffect, useRef, useState } from "react";
import { api, toAppError } from "./api";
import type { AppError, DraftResource, Issue, JsonObject, JsonValue, MissingRef } from "./types";

export type SaveState =
  | { kind: "clean" }
  | { kind: "dirty" }
  | { kind: "saving" }
  | { kind: "saved"; at: string }
  | { kind: "conflict"; message: string }
  | { kind: "error"; message: string };

export interface DraftController {
  loading: boolean;
  loadError: AppError | null;
  draft: DraftResource | null;
  body: JsonObject;
  revision: number;
  saveState: SaveState;
  issues: Issue[];
  /** path -> first error message, for inline field errors. */
  errorByPath: Record<string, string>;
  publishing: boolean;
  /** Dangling references to deleted resources; non-empty means disabled. */
  missing: MissingRef[];

  setBody: (next: JsonObject) => void;
  setField: (key: string, value: JsonValue) => void;
  saveNow: () => Promise<boolean>;
  validate: () => Promise<void>;
  publish: () => Promise<boolean>;
  reload: () => Promise<void>;
  checkHealth: () => Promise<void>;
}

const DEBOUNCE_MS = 800;

export function useDraft(id: string | undefined): DraftController {
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<AppError | null>(null);
  const [draft, setDraft] = useState<DraftResource | null>(null);
  const [body, setBodyState] = useState<JsonObject>({});
  const [revision, setRevision] = useState(0);
  const [saveState, setSaveState] = useState<SaveState>({ kind: "clean" });
  const [issues, setIssues] = useState<Issue[]>([]);
  const [publishing, setPublishing] = useState(false);
  const [missing, setMissing] = useState<MissingRef[]>([]);

  // Autosave is enabled once a draft is persisted (revision >= 1).
  const autosaveRef = useRef(false);
  const timerRef = useRef<number | null>(null);
  const bodyRef = useRef<JsonObject>({});
  const revisionRef = useRef(0);

  const checkHealth = useCallback(async () => {
    if (!id) return;
    try {
      const h = await api.resourceHealth(id);
      setMissing(h.missing);
    } catch {
      /* non-fatal */
    }
  }, [id]);

  const load = useCallback(async () => {
    if (!id) return;
    setLoading(true);
    setLoadError(null);
    try {
      const d = await api.getResource(id);
      setDraft(d);
      setBodyState(d.body);
      bodyRef.current = d.body;
      setRevision(d.revision);
      revisionRef.current = d.revision;
      autosaveRef.current = d.revision >= 1; // existing draft → autosave on
      setSaveState({ kind: "clean" });
      setIssues([]);
      void checkHealth();
    } catch (e) {
      setLoadError(toAppError(e));
    } finally {
      setLoading(false);
    }
  }, [id]);

  useEffect(() => {
    void load();
    return () => {
      if (timerRef.current) window.clearTimeout(timerRef.current);
    };
  }, [load]);

  const doSave = useCallback(async (): Promise<boolean> => {
    if (!id) return false;
    setSaveState({ kind: "saving" });
    try {
      const { revision: newRev } = await api.saveDraft(id, revisionRef.current, bodyRef.current);
      revisionRef.current = newRev;
      setRevision(newRev);
      autosaveRef.current = true;
      setSaveState({ kind: "saved", at: new Date().toLocaleTimeString() });
      return true;
    } catch (e) {
      const err = toAppError(e);
      if (err.code === "conflict") {
        setSaveState({ kind: "conflict", message: err.message });
      } else {
        setSaveState({ kind: "error", message: err.message });
      }
      return false;
    }
  }, [id]);

  const scheduleAutosave = useCallback(() => {
    if (!autosaveRef.current) return;
    if (timerRef.current) window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => {
      void doSave();
    }, DEBOUNCE_MS);
  }, [doSave]);

  const setBody = useCallback(
    (next: JsonObject) => {
      bodyRef.current = next;
      setBodyState(next);
      setSaveState({ kind: "dirty" });
      scheduleAutosave();
    },
    [scheduleAutosave]
  );

  const setField = useCallback(
    (key: string, value: JsonValue) => {
      setBody({ ...bodyRef.current, [key]: value });
    },
    [setBody]
  );

  const saveNow = useCallback(async () => {
    if (timerRef.current) window.clearTimeout(timerRef.current);
    return doSave();
  }, [doSave]);

  const validate = useCallback(async () => {
    if (!id) return;
    // Validation reads the persisted draft, so flush local edits first.
    if (saveState.kind === "dirty" || saveState.kind === "saving") {
      const ok = await saveNow();
      if (!ok) return;
    }
    try {
      const result = await api.validateResource(id);
      setIssues(result.issues);
    } catch (e) {
      setSaveState({ kind: "error", message: toAppError(e).message });
    }
  }, [id, saveState.kind, saveNow]);

  const publish = useCallback(async (): Promise<boolean> => {
    if (!id) return false;
    setPublishing(true);
    try {
      const ok = await saveNow();
      if (!ok) {
        setPublishing(false);
        return false;
      }
      await api.publishResource(id);
      await load();
      setPublishing(false);
      return true;
    } catch (e) {
      const err = toAppError(e);
      if (err.fieldErrors) {
        setIssues(err.fieldErrors.map((f) => ({ ...f, severity: "error" as const })));
      }
      setSaveState({ kind: "error", message: err.message });
      setPublishing(false);
      return false;
    }
  }, [id, saveNow, load]);

  const errorByPath: Record<string, string> = {};
  for (const i of issues) {
    if (i.severity === "error" && !errorByPath[i.path]) errorByPath[i.path] = i.message;
  }

  return {
    loading,
    loadError,
    draft,
    body,
    revision,
    saveState,
    issues,
    errorByPath,
    publishing,
    missing,
    setBody,
    setField,
    saveNow,
    validate,
    publish,
    reload: load,
    checkHealth,
  };
}
