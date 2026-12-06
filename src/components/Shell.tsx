// Persistent workspace shell: top bar + navigation rail + routed content
// (spec §2 "persistent workspace shell"). The nav rail collapses to icons under
// a constrained width.

import { NavLink, Outlet, useLocation } from "react-router-dom";

interface NavItem {
  to: string;
  label: string;
  icon: string;
  ready: boolean;
}

const NAV: NavItem[] = [
  { to: "/overview", label: "Overview", icon: "◎", ready: true },
  { to: "/agents", label: "Agents", icon: "◆", ready: true },
  { to: "/skills", label: "Skills", icon: "✦", ready: true },
  { to: "/tools", label: "Tools", icon: "⚙", ready: true },
  { to: "/mcp", label: "MCP", icon: "⧉", ready: true },
  { to: "/models", label: "Models", icon: "◈", ready: true },
  { to: "/providers", label: "Providers", icon: "⚡", ready: true },
  { to: "/knowledge", label: "Knowledge", icon: "❖", ready: true },
  { to: "/workflows", label: "Workflows", icon: "⤳", ready: true },
  { to: "/evaluators", label: "Evaluators", icon: "✓", ready: true },
  { to: "/executions", label: "Executions", icon: "▸", ready: true },
  { to: "/settings", label: "Settings", icon: "⌘", ready: true },
];

export function Shell() {
  const location = useLocation();
  return (
    <div className="shell">
      <a className="skiplink" href="#main-content">
        Skip to content
      </a>
      <header className="topbar">
        <div className="topbar__brand">
          <span className="topbar__logo" aria-hidden="true" />
          <span className="topbar__title">AGENT STUDIO</span>
        </div>
        <Breadcrumb path={location.pathname} />
        <div className="topbar__spacer" />
        <span className="topbar__workspace">Local Workspace</span>
      </header>

      <div className="shell__body">
        <nav className="navrail" aria-label="Primary">
          {NAV.map((item) => (
            <NavLink
              key={item.to}
              to={item.to}
              className={({ isActive }) =>
                `navrail__item${isActive ? " is-active" : ""}${item.ready ? "" : " is-later"}`
              }
            >
              <span className="navrail__icon" aria-hidden="true">
                {item.icon}
              </span>
              <span className="navrail__label">{item.label}</span>
              {!item.ready && <span className="navrail__soon">soon</span>}
            </NavLink>
          ))}
        </nav>

        <main className="content" id="main-content" tabIndex={-1}>
          <Outlet />
        </main>
      </div>
    </div>
  );
}

function Breadcrumb({ path }: { path: string }) {
  const parts = path.split("/").filter(Boolean);
  if (parts.length === 0) return <span className="breadcrumb">/ Overview</span>;
  return (
    <span className="breadcrumb">
      {parts.map((p, i) => (
        <span key={i}>
          <span className="breadcrumb__sep"> / </span>
          <span className="breadcrumb__part">{titleize(p)}</span>
        </span>
      ))}
    </span>
  );
}

function titleize(s: string) {
  if (s.length > 20) return s.slice(0, 8) + "…";
  return s.charAt(0).toUpperCase() + s.slice(1);
}
