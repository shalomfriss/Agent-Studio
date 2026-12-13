// TypeScript mirror of the canonical data contracts (src-tauri/src/contracts.rs).
// Bodies travel as camelCase JSON across the IPC boundary.

export type ResourceKind =
  | "agent"
  | "skill"
  | "tool"
  | "mcp"
  | "model"
  | "workflow"
  | "evaluator"
  | "knowledge";

export type ResourceStatus = "draft" | "published" | "archived";

export interface VersionRef {
  id: string;
  version: string;
}

// ---- Transport DTOs (registry::*) ----

export interface MissingRef {
  id: string;
  path: string;
  rel: string;
}

export interface ResourceSummary {
  id: string;
  kind: ResourceKind;
  slug: string;
  name: string;
  status: ResourceStatus;
  latestVersion: string | null;
  updatedAt: string;
  hasDraft: boolean;
  draftRevision: number | null;
  broken: boolean;
  missing: MissingRef[];
}

export interface HealthReport {
  ok: boolean;
  missing: MissingRef[];
}

export interface DraftResource {
  id: string;
  kind: ResourceKind;
  slug: string;
  name: string;
  status: ResourceStatus;
  revision: number;
  latestVersion: string | null;
  hasDraft: boolean;
  body: JsonObject;
}

export interface VersionInfo {
  version: string;
  contentHash: string;
  createdAt: string;
}

export interface Issue {
  path: string;
  message: string;
  severity: "error" | "warning";
}

export interface ValidationResult {
  ok: boolean;
  issues: Issue[];
}

export interface PublishResult {
  version: string;
  contentHash: string;
}

// ---- Error contract (error.rs::AppError) ----

export type ErrorCode =
  | "bad_request"
  | "forbidden"
  | "not_found"
  | "conflict"
  | "unprocessable"
  | "throttled"
  | "internal";

export interface FieldError {
  path: string;
  message: string;
}

export interface AppError {
  code: ErrorCode;
  message: string;
  fieldErrors?: FieldError[];
  retryable: boolean;
}

// ---- Runtime (runtime::store) ----

export type RunStatus =
  | "queued"
  | "running"
  | "awaiting_approval"
  | "succeeded"
  | "failed"
  | "canceled"
  | "timed_out";

export interface Usage {
  turns: number;
  maxTurns: number;
  toolCalls: number;
  maxToolCalls: number;
  inputTokens: number;
  outputTokens: number;
  maxInputTokens: number;
  maxOutputTokens: number;
  elapsedMs: number;
  timeoutMs: number;
}

export interface RunSummary {
  id: string;
  agentId: string | null;
  agentVersion: string | null;
  name: string;
  status: RunStatus;
  createdAt: string;
  endedAt: string | null;
}

export interface RunDetail {
  id: string;
  agentId: string | null;
  agentVersion: string | null;
  name: string;
  ephemeral: boolean;
  status: RunStatus;
  input: JsonValue;
  output: JsonValue | null;
  error: JsonValue | null;
  usage: Usage | null;
  createdAt: string;
  endedAt: string | null;
}

export interface RunEventDto {
  seq: number;
  kind: string;
  payload: JsonObject;
  at: string;
}

export interface StartRunResult {
  runId: string;
}

export interface ApprovalRow {
  id: string;
  runId: string;
  toolId: string;
  operation: string;
  status: "pending" | "approved" | "denied" | "expired";
  reason: string | null;
  createdAt: string;
  expiresAt: string;
}

/** A generated export artifact (skill/agent → file content). */
export interface ExportResult {
  filename: string;
  content: string;
  language: "markdown" | "python" | "json";
}

export interface SecretRef {
  name: string;
  description: string | null;
  hasValue: boolean;
  updatedAt: string;
}

export interface ProviderConnection {
  provider: "anthropic" | "openai" | "litellm" | "claude-cli" | "codex-cli";
  kind: "api" | "cli";
  modelId: string;
  apiBase: string | null;
  hasKey: boolean;
  available: boolean;
  isDefault: boolean;
  modelProfileId: string | null;
}

/** Envelope for the `run-event` Tauri event. */
export interface RunEventEnvelope {
  runId: string;
  event: RunEventDto;
}

export const TERMINAL_STATUSES: RunStatus[] = [
  "succeeded",
  "failed",
  "canceled",
  "timed_out",
];

// ---- JSON helpers ----

export type JsonValue =
  | string
  | number
  | boolean
  | null
  | JsonValue[]
  | { [k: string]: JsonValue };
export type JsonObject = { [k: string]: JsonValue };

// ---- Body shapes (for editor convenience; validated in Rust) ----

export type SkillActivation = "always" | "on_demand";
export type ToolApproval = "never" | "always" | "on_write";
export type ToolAdapterKind = "local" | "http" | "mcp";
export type ToolOperation = "read" | "write" | "destructive";
export type AgentMode = "single" | "adaptive";
export type OutputMode = "structured" | "text";
export type SideEffects = "approval_required" | "allowed" | "none";

export interface AgentBody {
  schemaVersion: number;
  id: string;
  name: string;
  slug: string;
  description: string;
  objective: string;
  tags: string[];
  icon: string | null;
  model: { profileId: string; version: string | null; temperature?: number; fallbackProfileId?: string };
  instructions: string;
  skills: { id: string; version: string; activation: SkillActivation }[];
  tools: { id: string; version: string; scopes: string[]; approval: ToolApproval; timeoutMs?: number }[];
  /** Attached local MCP servers; their tools are discovered at run time. */
  mcpServers?: { id: string; version: string; approval?: ToolApproval }[];
  context: { sources: VersionRef[]; maxRetrievedChunks: number };
  memory: { working: boolean; persistent: boolean };
  inputSchema: JsonObject;
  outputSchema: JsonObject;
  outputMode: OutputMode;
  execution: {
    mode: AgentMode;
    maxTurns: number;
    maxToolCalls: number;
    maxRetries: number;
    timeoutMs: number;
    maxInputTokens: number;
    maxOutputTokens: number;
    streaming: boolean;
  };
  policy: {
    networkAllowlist: string[];
    filesystemRoots: string[];
    sideEffects: SideEffects;
    secretRefs: string[];
  };
  evaluators: { id: string; version: string; blocking: boolean }[];
  retentionDays: number;
}

export interface SkillResource {
  artifactId: string;
  path: string;
  name?: string;
  mimeType?: string;
  size?: number;
}

export interface SkillBody {
  id: string;
  name: string;
  slug: string;
  description: string;
  instructions: string;
  activation: SkillActivation;
  tags: string[];
  dependencies: VersionRef[];
  requiredTools: string[];
  resources: SkillResource[];
}

export interface ArtifactMeta {
  id: string;
  name: string;
  mimeType: string;
  size: number;
  contentHash: string;
  createdAt: string;
}

export interface KnowledgeBody {
  id: string;
  name: string;
  slug: string;
  description: string;
  content: string;
  tags: string[];
}

export interface ToolBody {
  id: string;
  name: string;
  slug: string;
  description: string;
  inputSchema: JsonObject;
  outputSchema: JsonObject | null;
  adapter: ToolAdapterKind;
  adapterRef: string;
  operation: ToolOperation;
  scopes: string[];
  timeoutMs: number;
  idempotent: boolean;
  files?: { artifactId: string; path: string; name?: string; mimeType?: string; size?: number }[];
}

export type McpTransport = "stdio" | "http" | "sse";
export interface McpBody {
  id: string;
  name: string;
  slug: string;
  description: string;
  transport: McpTransport;
  command: string;
  args: string[];
  url: string;
  env: string[];
  enabled: boolean;
}

export type WorkflowNodeType = "input" | "output" | "agent" | "condition" | "transform";

export interface WorkflowNode {
  id: string;
  type: WorkflowNodeType;
  label?: string;
  agent?: { id: string; version: string | null };
  config?: JsonObject;
  errorPolicy?: "fail_fast" | "continue";
  position?: { x: number; y: number };
  start?: boolean;
  finish?: boolean;
}

export interface WorkflowEdge {
  id: string;
  from: { nodeId: string; port?: string; path?: string };
  to: { nodeId: string; port?: string };
  branch?: "true" | "false";
}

export interface WorkflowBody {
  id: string;
  name: string;
  slug: string;
  description: string;
  inputSchema: JsonObject;
  outputSchema: JsonObject;
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
  maxConcurrency: number;
}

/** Full LiteLLM / OpenAI-compatible completion parameters (all optional). */
export interface ModelParams {
  temperature?: number | null;
  maxTokens?: number | null;
  topP?: number | null;
  topK?: number | null;
  frequencyPenalty?: number | null;
  presencePenalty?: number | null;
  stop?: string[];
  seed?: number | null;
  responseFormat?: "text" | "json_object" | "json_schema" | null;
  reasoningEffort?: "low" | "medium" | "high" | null;
  n?: number | null;
  extraHeaders?: Record<string, string>;
  extraParams?: JsonObject;
}

export interface ModelBody {
  id: string;
  name: string;
  slug: string;
  description: string;
  provider: string;
  modelId: string;
  endpointRef: string | null;
  credentialRef: string | null;
  /** OpenAI-compatible base URL (litellm / custom openai endpoints). */
  apiBase?: string | null;
  capabilities: { tools: boolean; structuredOutput: boolean; streaming: boolean; reasoning: boolean };
  contextLimit: number;
  /** Deprecated: use params.temperature. Kept for back-compat. */
  defaultTemperature: number | null;
  params?: ModelParams;
}
