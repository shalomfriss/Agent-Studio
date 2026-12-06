// Accessible form + display primitives. Labels above fields, help text, inline
// errors, required indicators (spec §17 Forms). All styling via CSS tokens.

import { ReactNode, SelectHTMLAttributes, TextareaHTMLAttributes, InputHTMLAttributes } from "react";

let fieldSeq = 0;
function useId(prefix: string) {
  // Stable-enough id for label/control association within a render tree.
  return `${prefix}-${(fieldSeq++).toString(36)}`;
}

export function Field({
  label,
  required,
  help,
  error,
  children,
  htmlFor,
}: {
  label: string;
  required?: boolean;
  help?: string;
  error?: string;
  children: ReactNode;
  htmlFor?: string;
}) {
  return (
    <div className={`field${error ? " field--error" : ""}`}>
      <label className="field__label" htmlFor={htmlFor}>
        {label}
        {required && <span className="field__req" aria-hidden="true"> *</span>}
      </label>
      {children}
      {help && !error && <div className="field__help">{help}</div>}
      {error && (
        <div className="field__error" role="alert">
          {error}
        </div>
      )}
    </div>
  );
}

export function TextInput(props: InputHTMLAttributes<HTMLInputElement>) {
  return <input className="input" {...props} />;
}

export function TextArea(props: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea className="input input--area" {...props} />;
}

export function Select({
  children,
  ...props
}: SelectHTMLAttributes<HTMLSelectElement>) {
  return (
    <select className="input input--select" {...props}>
      {children}
    </select>
  );
}

export function Button({
  variant = "default",
  children,
  ...props
}: {
  variant?: "primary" | "default" | "ghost" | "danger";
} & InputHTMLAttributes<HTMLButtonElement>) {
  return (
    <button className={`btn btn--${variant}`} {...(props as any)}>
      {children}
    </button>
  );
}

export function Badge({
  tone = "neutral",
  children,
  title,
}: {
  tone?: "neutral" | "accent" | "success" | "warning" | "danger";
  children: ReactNode;
  title?: string;
}) {
  return (
    <span className={`badge badge--${tone}`} title={title}>
      {children}
    </span>
  );
}

export function StatusBadge({ status, hasDraft }: { status: string; hasDraft?: boolean }) {
  if (status === "published")
    return <Badge tone="success">{hasDraft ? "Published · draft" : "Published"}</Badge>;
  if (status === "archived") return <Badge tone="neutral">Archived</Badge>;
  return <Badge tone="warning">Draft</Badge>;
}

export { useId };
