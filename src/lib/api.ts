// Typed wrappers over Tauri IPC commands (the control-plane client).
//
// Every command returns `Result<T, AppError>` on the Rust side; a rejected
// invoke carries the serialized AppError, which we normalize so the UI can
// render field errors and actionable messages uniformly.

import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppError,
  ApprovalRow,
  ArtifactMeta,
  DraftResource,
  HealthReport,
  ExportResult,
  JsonObject,
  JsonValue,
  PublishResult,
  ResourceKind,
  ResourceStatus,
  ResourceSummary,
  ProviderConnection,
  RunDetail,
  RunEventDto,
  RunEventEnvelope,
  RunSummary,
  SecretRef,
  StartRunResult,
  ValidationResult,
  VersionInfo,
} from "./types";

export function isAppError(e: unknown): e is AppError {
  return (
    typeof e === "object" &&
    e !== null &&
    "code" in e &&
    "message" in e &&
    typeof (e as AppError).message === "string"
  );
}

/** Narrow an unknown throwable to an AppError (or synthesize one). */
export function toAppError(e: unknown): AppError {
  if (isAppError(e)) return e;
  return {
    code: "internal",
    message: typeof e === "string" ? e : "Unexpected error",
    retryable: false,
  };
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    throw toAppError(e);
  }
}

export const api = {
  listResources(params: {
    kind?: ResourceKind;
    query?: string;
    status?: ResourceStatus;
  }): Promise<ResourceSummary[]> {
    return call("list_resources", params);
  },

  getResource(id: string): Promise<DraftResource> {
    return call("get_resource", { id });
  },

  createResource(kind: ResourceKind, name: string): Promise<DraftResource> {
    return call("create_resource", { kind, name });
  },

  saveDraft(id: string, revision: number, body: JsonObject): Promise<{ revision: number }> {
    return call("save_draft", { id, revision, body });
  },

  validateResource(id: string): Promise<ValidationResult> {
    return call("validate_resource", { id });
  },

  publishResource(id: string): Promise<PublishResult> {
    return call("publish_resource", { id });
  },

  cloneResource(id: string): Promise<DraftResource> {
    return call("clone_resource", { id });
  },

  archiveResource(id: string): Promise<void> {
    return call("archive_resource", { id });
  },

  resourceDependents(id: string): Promise<ResourceSummary[]> {
    return call("resource_dependents", { id });
  },

  deleteResource(id: string): Promise<void> {
    return call("delete_resource", { id });
  },

  resourceHealth(id: string): Promise<HealthReport> {
    return call("resource_health", { id });
  },

  listVersions(id: string): Promise<VersionInfo[]> {
    return call("list_versions", { id });
  },

  // ---- Runtime ----

  startRun(agentId: string, input: JsonValue): Promise<StartRunResult> {
    return call("start_run", { agentId, input });
  },

  replayRun(runId: string): Promise<StartRunResult> {
    return call("replay_run", { runId });
  },

  getRun(runId: string): Promise<RunDetail> {
    return call("get_run", { runId });
  },

  listRunEvents(runId: string, afterSeq = 0): Promise<RunEventDto[]> {
    return call("list_run_events", { runId, afterSeq });
  },

  cancelRun(runId: string): Promise<void> {
    return call("cancel_run", { runId });
  },

  listRuns(agentId?: string, kind?: string): Promise<RunSummary[]> {
    return call("list_runs", { agentId, kind });
  },

  listChildRuns(runId: string): Promise<RunSummary[]> {
    return call("list_child_runs", { runId });
  },

  validateWorkflow(id: string): Promise<ValidationResult> {
    return call("validate_workflow", { id });
  },

  startWorkflow(workflowId: string, input: JsonValue): Promise<StartRunResult> {
    return call("start_workflow", { workflowId, input });
  },

  listApprovals(runId: string): Promise<ApprovalRow[]> {
    return call("list_approvals", { runId });
  },

  decideApproval(approvalId: string, approve: boolean, reason?: string): Promise<void> {
    return call("decide_approval", { approvalId, approve, reason });
  },

  // ---- Secrets ----

  listSecrets(): Promise<SecretRef[]> {
    return call("list_secrets");
  },

  setSecret(name: string, value: string, description?: string): Promise<void> {
    return call("set_secret", { name, value, description });
  },

  deleteSecret(name: string): Promise<void> {
    return call("delete_secret", { name });
  },

  testModelConnection(id: string): Promise<string> {
    return call("test_model_connection", { id });
  },

  // ---- Export ----

  exportResource(id: string, format: string): Promise<ExportResult> {
    return call("export_resource", { id, format });
  },

  saveTextFile(path: string, content: string): Promise<void> {
    return call("save_text_file", { path, content });
  },

  // ---- Provider connections (API accounts) ----

  listProviders(): Promise<ProviderConnection[]> {
    return call("list_providers");
  },

  connectProvider(provider: string, apiKey: string, modelId: string, apiBase?: string): Promise<void> {
    return call("connect_provider", { provider, apiKey, modelId, apiBase: apiBase ?? null });
  },

  disconnectProvider(provider: string): Promise<void> {
    return call("disconnect_provider", { provider });
  },

  setDefaultProvider(provider: string): Promise<void> {
    return call("set_default_provider", { provider });
  },

  clearDefaultProvider(): Promise<void> {
    return call("clear_default_provider");
  },

  testProvider(provider: string): Promise<string> {
    return call("test_provider", { provider });
  },

  // ---- Artifacts (skill resource files) ----

  createArtifact(name: string, mimeType: string, content: Uint8Array): Promise<ArtifactMeta> {
    // Tauri serializes a number[] into Rust's Vec<u8>.
    return call("create_artifact", { name, mimeType, content: Array.from(content) });
  },

  getArtifactText(id: string): Promise<string> {
    return call("get_artifact_text", { id });
  },

  deleteArtifact(id: string): Promise<void> {
    return call("delete_artifact", { id });
  },
};

/**
 * Subscribe to live run events. The callback fires for the given run id only.
 * Returns an unsubscribe function.
 */
export async function onRunEvent(
  runId: string,
  cb: (event: RunEventDto) => void
): Promise<() => void> {
  const unlisten = await listen<RunEventEnvelope>("run-event", (e) => {
    if (e.payload.runId === runId) cb(e.payload.event);
  });
  return unlisten;
}

/**
 * Subscribe to live run events for ALL runs (the callback receives the run id).
 * Used by the workflow playground to fold child agent-run events (model output,
 * tool calls, evaluations) into each node's trace. Returns an unsubscribe fn.
 */
export async function onAnyRunEvent(
  cb: (runId: string, event: RunEventDto) => void
): Promise<() => void> {
  const unlisten = await listen<RunEventEnvelope>("run-event", (e) => {
    cb(e.payload.runId, e.payload.event);
  });
  return unlisten;
}
