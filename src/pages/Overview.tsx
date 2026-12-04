// Overview (spec §2 /overview): recent resources, quick create, workspace health.
// Runs/approvals arrive with the runtime (Milestone 2).

import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { api, toAppError } from "../lib/api";
import type { ResourceSummary } from "../lib/types";
import { Button, StatusBadge } from "../components/ui/controls";
import { useToast } from "../lib/toast";

export function Overview() {
  const [items, setItems] = useState<ResourceSummary[]>([]);
  const navigate = useNavigate();
  const toast = useToast();

  useEffect(() => {
    api
      .listResources({})
      .then(setItems)
      .catch((e) => toast.error(toAppError(e).message));
  }, [toast]);

  const counts = {
    agent: items.filter((i) => i.kind === "agent").length,
    skill: items.filter((i) => i.kind === "skill").length,
    tool: items.filter((i) => i.kind === "tool").length,
    model: items.filter((i) => i.kind === "model").length,
  };
  const recent = [...items]
    .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))
    .slice(0, 8);

  async function quickCreate(kind: "agent" | "skill" | "tool" | "model") {
    try {
      const d = await api.createResource(kind, `New ${kind}`);
      navigate(`/${kind}s/${d.id}`);
    } catch (e) {
      toast.error(toAppError(e).message);
    }
  }

  return (
    <div className="page">
      <div className="page__head">
        <h1 className="page__title">Overview</h1>
      </div>

      <div className="overview__stats">
        <Stat label="Agents" value={counts.agent} />
        <Stat label="Skills" value={counts.skill} />
        <Stat label="Tools" value={counts.tool} />
        <Stat label="Models" value={counts.model} />
      </div>

      <div className="overview__cols">
        <section className="panel">
          <h2 className="panel__title">Quick create</h2>
          <div className="overview__create">
            <Button variant="primary" onClick={() => quickCreate("agent")}>
              New agent
            </Button>
            <Button onClick={() => quickCreate("skill")}>New skill</Button>
            <Button onClick={() => quickCreate("tool")}>New tool</Button>
            <Button onClick={() => quickCreate("model")}>New model</Button>
          </div>
          <p className="panel__hint">
            Agents reference published skills, tools and model profiles. Publishing pins every
            dependency to an exact version.
          </p>
        </section>

        <section className="panel">
          <h2 className="panel__title">Recently updated</h2>
          {recent.length === 0 ? (
            <p className="panel__hint">Nothing yet.</p>
          ) : (
            <ul className="recent">
              {recent.map((r) => (
                <li
                  key={r.id}
                  className="recent__item"
                  onClick={() => navigate(`/${r.kind}s/${r.id}`)}
                >
                  <span className="recent__kind mono">{r.kind}</span>
                  <span className="recent__name">{r.name}</span>
                  <StatusBadge status={r.status} hasDraft={r.hasDraft} />
                </li>
              ))}
            </ul>
          )}
        </section>
      </div>
    </div>
  );
}

function Stat({ label, value }: { label: string; value: number }) {
  return (
    <div className="stat">
      <div className="stat__value">{value}</div>
      <div className="stat__label">{label}</div>
    </div>
  );
}
