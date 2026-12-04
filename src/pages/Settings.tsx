// Settings · Secrets (spec §2 /settings). Secret values are stored in the OS
// keychain; only names + metadata are shown here. Manifests reference secrets by
// name and the harness injects values into authorized adapters only.

import { useCallback, useEffect, useState } from "react";
import { api, toAppError } from "../lib/api";
import type { SecretRef } from "../lib/types";
import { Field, TextInput, Button } from "../components/ui/controls";
import { useToast } from "../lib/toast";

export function Settings() {
  const [secrets, setSecrets] = useState<SecretRef[]>([]);
  const [name, setName] = useState("");
  const [value, setValue] = useState("");
  const [description, setDescription] = useState("");
  const toast = useToast();

  const refresh = useCallback(() => {
    api.listSecrets().then(setSecrets).catch((e) => toast.error(toAppError(e).message));
  }, [toast]);

  useEffect(() => refresh(), [refresh]);

  async function save() {
    if (!name.trim() || !value) {
      toast.error("Name and value are required");
      return;
    }
    try {
      await api.setSecret(name.trim(), value, description || undefined);
      toast.success("Secret stored in keychain");
      setName("");
      setValue("");
      setDescription("");
      refresh();
    } catch (e) {
      toast.error(toAppError(e).message);
    }
  }

  async function remove(n: string) {
    try {
      await api.deleteSecret(n);
      toast.success("Secret deleted");
      refresh();
    } catch (e) {
      toast.error(toAppError(e).message);
    }
  }

  return (
    <div className="page">
      <div className="page__head">
        <h1 className="page__title">Settings · Secrets</h1>
      </div>

      <div className="overview__cols">
        <section className="panel">
          <h2 className="panel__title">Add a secret</h2>
          <Field label="Name" help="The reference used in model/tool manifests (e.g. ANTHROPIC_API_KEY).">
            <TextInput className="input mono" value={name} onChange={(e) => setName(e.target.value)} />
          </Field>
          <Field label="Value" help="Stored in the OS keychain; never shown again or written to traces.">
            <TextInput type="password" value={value} onChange={(e) => setValue(e.target.value)} />
          </Field>
          <Field label="Description">
            <TextInput value={description} onChange={(e) => setDescription(e.target.value)} />
          </Field>
          <Button variant="primary" onClick={save}>
            Store secret
          </Button>
        </section>

        <section className="panel">
          <h2 className="panel__title">Stored secrets</h2>
          {secrets.length === 0 ? (
            <p className="panel__hint">No secrets yet.</p>
          ) : (
            <ul className="recent">
              {secrets.map((s) => (
                <li key={s.name} className="recent__item">
                  <span className="recent__name mono">{s.name}</span>
                  <span className={`badge badge--${s.hasValue ? "success" : "warning"}`}>
                    {s.hasValue ? "In keychain" : "Missing value"}
                  </span>
                  <button className="link link--danger" onClick={() => remove(s.name)}>
                    Delete
                  </button>
                </li>
              ))}
            </ul>
          )}
          <p className="panel__hint">Values are injected into authorized adapters only — not into prompts or the UI.</p>
        </section>
      </div>
    </div>
  );
}
