// Generic registry list (spec §2 "Resource list"): search by name/tag, filter by
// status, show latest published version + draft indicator, last updated, actions.

import { useCallback, useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { api, toAppError } from "../lib/api";
import type { MissingRef, ResourceKind, ResourceStatus, ResourceSummary } from "../lib/types";
import { Badge, Button, StatusBadge } from "../components/ui/controls";
import { useToast } from "../lib/toast";

function missingSummary(missing: MissingRef[]): string {
  return "Missing: " + missing.map((m) => `${m.rel} ${m.id}`).join(", ");
}

const KIND_LABEL: Record<ResourceKind, string> = {
  agent: "Agents",
  skill: "Skills",
  tool: "Tools",
  mcp: "MCP Servers",
  model: "Models",
  workflow: "Workflows",
  evaluator: "Evaluators",
  knowledge: "Knowledge",
};

const EDIT_ROUTE: Record<ResourceKind, string> = {
  agent: "agents",
  skill: "skills",
  tool: "tools",
  mcp: "mcp",
  model: "models",
  workflow: "workflows",
  evaluator: "evaluators",
  knowledge: "knowledge",
};

export function ResourceList({ kind }: { kind: ResourceKind }) {
  const [items, setItems] = useState<ResourceSummary[]>([]);
  const [query, setQuery] = useState("");
  const [status, setStatus] = useState<ResourceStatus | "">("");
  const [loading, setLoading] = useState(true);
  const navigate = useNavigate();
  const toast = useToast();

  const refresh = useCallback(async () => {
    setLoading(true);
    try {
      const list = await api.listResources({
        kind,
        query: query || undefined,
        status: status || undefined,
      });
      setItems(list);
    } catch (e) {
      toast.error(toAppError(e).message);
    } finally {
      setLoading(false);
    }
  }, [kind, query, status, toast]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  async function create() {
    try {
      const d = await api.createResource(kind, `New ${kind}`);
      navigate(`/${EDIT_ROUTE[kind]}/${d.id}`);
    } catch (e) {
      toast.error(toAppError(e).message);
    }
  }

  async function clone(id: string, e: React.MouseEvent) {
    e.stopPropagation();
    try {
      const d = await api.cloneResource(id);
      toast.success("Cloned");
      navigate(`/${EDIT_ROUTE[kind]}/${d.id}`);
    } catch (err) {
      toast.error(toAppError(err).message);
    }
  }

  async function archive(id: string, e: React.MouseEvent) {
    e.stopPropagation();
    try {
      await api.archiveResource(id);
      toast.success("Archived");
      void refresh();
    } catch (err) {
      toast.error(toAppError(err).message);
    }
  }

  async function remove(item: ResourceSummary, e: React.MouseEvent) {
    e.stopPropagation();
    try {
      // Warn about interconnections: what references this resource.
      const deps = await api.resourceDependents(item.id);
      let msg = `Permanently delete "${item.name}"? This cannot be undone.`;
      if (deps.length > 0) {
        const names = deps.map((d) => `• ${d.name} (${d.kind})`).join("\n");
        msg += `\n\n${deps.length} item(s) reference it and will be DISABLED until you remove or re-add the reference:\n${names}`;
      }
      if (!window.confirm(msg)) return;
      await api.deleteResource(item.id);
      toast.success(`Deleted ${item.name}`);
      void refresh();
    } catch (err) {
      toast.error(toAppError(err).message);
    }
  }

  const visible = items.filter((i) => (status === "" ? i.status !== "archived" : true));

  return (
    <div className="page">
      <div className="page__head">
        <h1 className="page__title">{KIND_LABEL[kind]}</h1>
        <Button variant="primary" onClick={create}>
          + New {kind === "mcp" ? "MCP server" : kind}
        </Button>
      </div>

      <div className="listtools">
        <input
          className="input listtools__search"
          placeholder={`Search ${kind}s by name or slug…`}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
          aria-label="Search resources"
        />
        <select
          className="input input--select listtools__status"
          value={status}
          onChange={(e) => setStatus(e.target.value as ResourceStatus | "")}
          aria-label="Filter by status"
        >
          <option value="">Active</option>
          <option value="draft">Draft</option>
          <option value="published">Published</option>
          <option value="archived">Archived</option>
        </select>
      </div>

      {loading ? (
        <div className="list__empty">Loading…</div>
      ) : visible.length === 0 ? (
        <div className="list__empty">
          No {kind}s yet. Create one to get started.
        </div>
      ) : (
        <table className="list">
          <thead>
            <tr>
              <th>Name</th>
              <th>Status</th>
              <th>Latest</th>
              <th>Updated</th>
              <th aria-label="Actions" />
            </tr>
          </thead>
          <tbody>
            {visible.map((item) => (
              <tr
                key={item.id}
                className={`list__row${item.broken ? " list__row--broken" : ""}`}
                tabIndex={0}
                onClick={() => navigate(`/${EDIT_ROUTE[kind]}/${item.id}`)}
                onKeyDown={(e) => e.key === "Enter" && navigate(`/${EDIT_ROUTE[kind]}/${item.id}`)}
              >
                <td>
                  <div className="list__name">{item.name}</div>
                  <div className="list__slug mono">{item.slug}</div>
                </td>
                <td>
                  {item.broken ? (
                    <Badge tone="danger" title={missingSummary(item.missing)}>
                      Disabled
                    </Badge>
                  ) : (
                    <StatusBadge status={item.status} hasDraft={item.hasDraft} />
                  )}
                </td>
                <td className="mono">{item.latestVersion ?? "—"}</td>
                <td className="list__muted">{formatDate(item.updatedAt)}</td>
                <td className="list__actions">
                  {kind === "workflow" && !item.broken && (
                    <button
                      className="iconbtn iconbtn--run"
                      title="Run workflow"
                      aria-label={`Run ${item.name}`}
                      onClick={(e) => {
                        e.stopPropagation();
                        navigate(`/workflow-run/${item.id}`);
                      }}
                    >
                      ▶
                    </button>
                  )}
                  <button className="link" onClick={(e) => clone(item.id, e)}>
                    Clone
                  </button>
                  {item.status !== "archived" && (
                    <button className="link" onClick={(e) => archive(item.id, e)}>
                      Archive
                    </button>
                  )}
                  <button className="link link--danger" onClick={(e) => remove(item, e)}>
                    Delete
                  </button>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}

function formatDate(iso: string) {
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleString(undefined, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" });
}
