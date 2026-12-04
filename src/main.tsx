import React from "react";
import ReactDOM from "react-dom/client";
import { createHashRouter, RouterProvider } from "react-router-dom";
import "./styles/global.css";
import "./styles/components.css";
import { Shell } from "./components/Shell";
import { ToastProvider } from "./lib/toast";
import { Overview } from "./pages/Overview";
import { ResourceList } from "./pages/ResourceList";
import { AgentEditor } from "./pages/AgentEditor";
import { SkillEditor } from "./pages/SkillEditor";
import { ToolEditor } from "./pages/ToolEditor";
import { McpEditor } from "./pages/McpEditor";
import { ModelEditor } from "./pages/ModelEditor";
import { Playground } from "./pages/Playground";
import { Executions, ExecutionDetail } from "./pages/Executions";
import { EvaluatorEditor } from "./pages/EvaluatorEditor";
import { WorkflowEditor } from "./pages/WorkflowEditor";
import { WorkflowPlayground } from "./pages/WorkflowPlayground";
import { Settings } from "./pages/Settings";
import { Providers } from "./pages/Providers";
import { KnowledgeEditor } from "./pages/KnowledgeEditor";

// Hash routing keeps deep links working inside the Tauri webview without a
// server rewrite. Routes mirror the spec's navigation table (§2).
const router = createHashRouter([
  {
    path: "/",
    element: <Shell />,
    children: [
      { index: true, element: <Overview /> },
      { path: "overview", element: <Overview /> },
      { path: "agents", element: <ResourceList kind="agent" /> },
      { path: "agents/:id", element: <AgentEditor /> },
      { path: "skills", element: <ResourceList kind="skill" /> },
      { path: "skills/:id", element: <SkillEditor /> },
      { path: "tools", element: <ResourceList kind="tool" /> },
      { path: "tools/:id", element: <ToolEditor /> },
      { path: "mcp", element: <ResourceList kind="mcp" /> },
      { path: "mcp/:id", element: <McpEditor /> },
      { path: "models", element: <ResourceList kind="model" /> },
      { path: "models/:id", element: <ModelEditor /> },
      { path: "providers", element: <Providers /> },
      { path: "playground/:id", element: <Playground /> },
      { path: "executions", element: <Executions /> },
      { path: "executions/:runId", element: <ExecutionDetail /> },
      { path: "evaluators", element: <ResourceList kind="evaluator" /> },
      { path: "evaluators/:id", element: <EvaluatorEditor /> },
      { path: "workflows", element: <ResourceList kind="workflow" /> },
      { path: "workflows/:id", element: <WorkflowEditor /> },
      { path: "workflow-run/:id", element: <WorkflowPlayground /> },
      { path: "settings", element: <Settings /> },
      { path: "knowledge", element: <ResourceList kind="knowledge" /> },
      { path: "knowledge/:id", element: <KnowledgeEditor /> },
    ],
  },
]);

ReactDOM.createRoot(document.getElementById("root") as HTMLElement).render(
  <React.StrictMode>
    <ToastProvider>
      <RouterProvider router={router} />
    </ToastProvider>
  </React.StrictMode>
);
