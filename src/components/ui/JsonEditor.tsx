// A monospace JSON editor with live parse feedback. Used for JSON Schema fields
// and the raw-body tab (spec §17: "schema-driven editors and raw JSON tab").

import { useEffect, useRef, useState } from "react";
import type { JsonValue } from "../../lib/types";

export function JsonEditor({
  value,
  onChange,
  rows = 12,
  ariaLabel,
}: {
  value: JsonValue;
  onChange: (next: JsonValue) => void;
  rows?: number;
  ariaLabel?: string;
}) {
  const [text, setText] = useState(() => pretty(value));
  const [error, setError] = useState<string | null>(null);
  const lastEmitted = useRef<string>(pretty(value));

  // Re-sync when the external value changes (e.g. switching resources), but not
  // when the change originated from our own parse (avoid cursor jumps).
  useEffect(() => {
    const incoming = pretty(value);
    if (incoming !== lastEmitted.current) {
      setText(incoming);
      lastEmitted.current = incoming;
      setError(null);
    }
  }, [value]);

  function handle(next: string) {
    setText(next);
    try {
      const parsed = JSON.parse(next) as JsonValue;
      setError(null);
      lastEmitted.current = JSON.stringify(parsed);
      onChange(parsed);
    } catch (e) {
      setError(e instanceof Error ? e.message : "Invalid JSON");
    }
  }

  return (
    <div className={`json-editor${error ? " json-editor--error" : ""}`}>
      <textarea
        className="json-editor__area mono"
        spellCheck={false}
        rows={rows}
        value={text}
        aria-label={ariaLabel ?? "JSON editor"}
        aria-invalid={!!error}
        onChange={(e) => handle(e.target.value)}
      />
      {error && (
        <div className="json-editor__error" role="alert">
          {error}
        </div>
      )}
    </div>
  );
}

function pretty(v: JsonValue): string {
  try {
    return JSON.stringify(v, null, 2);
  } catch {
    return "";
  }
}
