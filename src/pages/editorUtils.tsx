// Shared editor helpers: fetch published resources for pinned references, and a
// small editor for string arrays (allowlists, tags, scopes).

import { useEffect, useState } from "react";
import { api } from "../lib/api";
import type { ResourceKind, ResourceSummary } from "../lib/types";

/** Published resources of a kind, usable as pinned references. */
export function usePublished(kind: ResourceKind): ResourceSummary[] {
  const [items, setItems] = useState<ResourceSummary[]>([]);
  useEffect(() => {
    api
      .listResources({ kind, status: "published" })
      .then((list) => setItems(list.filter((i) => i.latestVersion)))
      .catch(() => setItems([]));
  }, [kind]);
  return items;
}

export function StringList({
  values,
  onChange,
  placeholder,
  ariaLabel,
}: {
  values: string[];
  onChange: (next: string[]) => void;
  placeholder?: string;
  ariaLabel?: string;
}) {
  const [draft, setDraft] = useState("");
  function add() {
    const v = draft.trim();
    if (!v || values.includes(v)) return;
    onChange([...values, v]);
    setDraft("");
  }
  return (
    <div className="stringlist">
      <div className="stringlist__chips">
        {values.length === 0 && <span className="stringlist__empty">None</span>}
        {values.map((v) => (
          <span key={v} className="chip">
            <span className="mono">{v}</span>
            <button
              className="chip__x"
              aria-label={`Remove ${v}`}
              onClick={() => onChange(values.filter((x) => x !== v))}
            >
              ×
            </button>
          </span>
        ))}
      </div>
      <div className="stringlist__add">
        <input
          className="input"
          value={draft}
          placeholder={placeholder}
          aria-label={ariaLabel ?? "Add value"}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              add();
            }
          }}
        />
        <button className="btn btn--default" onClick={add}>
          Add
        </button>
      </div>
    </div>
  );
}

/** Immutably set a nested key `body[outer][inner] = value`. */
export function setNested<T extends Record<string, any>>(
  body: T,
  outer: string,
  inner: string,
  value: unknown
): T {
  const section = { ...(body[outer] ?? {}), [inner]: value };
  return { ...body, [outer]: section };
}
