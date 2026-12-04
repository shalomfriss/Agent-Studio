// Accessible drag-and-drop file dropzone. Also offers a click/keyboard file
// picker so it works without a mouse (spec §17 keyboard access). Tauri's native
// OS drag-drop is disabled for this window so the webview receives real File
// objects with contents.

import { useRef, useState, DragEvent } from "react";

export function FileDropzone({
  onFiles,
  disabled,
  hint,
}: {
  onFiles: (files: File[]) => void;
  disabled?: boolean;
  hint?: string;
}) {
  const [over, setOver] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  function handleDrop(e: DragEvent<HTMLDivElement>) {
    e.preventDefault();
    setOver(false);
    if (disabled) return;
    const files = Array.from(e.dataTransfer.files);
    if (files.length) onFiles(files);
  }

  return (
    <div
      className={`dropzone${over ? " dropzone--over" : ""}${disabled ? " dropzone--disabled" : ""}`}
      role="button"
      tabIndex={0}
      aria-label="Drop files here or press Enter to browse"
      onClick={() => !disabled && inputRef.current?.click()}
      onKeyDown={(e) => {
        if ((e.key === "Enter" || e.key === " ") && !disabled) {
          e.preventDefault();
          inputRef.current?.click();
        }
      }}
      onDragOver={(e) => {
        e.preventDefault();
        if (!disabled) setOver(true);
      }}
      onDragLeave={() => setOver(false)}
      onDrop={handleDrop}
    >
      <div className="dropzone__icon" aria-hidden="true">
        ⬆
      </div>
      <div className="dropzone__text">
        {disabled ? "Uploading…" : "Drag files here, or click to browse"}
      </div>
      {hint && <div className="dropzone__hint">{hint}</div>}
      <input
        ref={inputRef}
        type="file"
        multiple
        className="sr-only"
        onChange={(e) => {
          const files = Array.from(e.target.files ?? []);
          if (files.length) onFiles(files);
          e.target.value = "";
        }}
      />
    </div>
  );
}
