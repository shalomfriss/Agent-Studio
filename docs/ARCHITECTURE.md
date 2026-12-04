# Architecture decisions

Decisions recorded during Milestone 0/1. Each notes the context and trade-off,
in the spirit of the spec's "record architectural decisions" exit condition.

## ADR-001 — Rust-native Tauri backend (not a bundled Node sidecar)

**Context.** The spec recommends a TypeScript HTTP API + SQLite server. Tauri's
native model is a Rust backend over IPC.

**Decision.** Implement the control plane (and, later, the harness) in Rust as
Tauri commands; the frontend talks over `invoke()`/events, not HTTP. SQLite via
`sqlx`.

**Consequences.** One self-contained binary, no Node runtime shipped, OS
keychain / sandbox available natively. The cost is reimplementing runtime pieces
(model/tool adapters, scheduler) in Rust rather than reusing TS. The error codes
(`bad_request`/`conflict`/`unprocessable`/…) deliberately mirror the spec's HTTP
status semantics so an HTTP transport can be added later without reshaping the
API.

## ADR-002 — One canonical contract, mirrored in two languages

**Context.** The spec mandates a single `AgentDefinition` schema for form,
storage, API, export and runtime compilation.

**Decision.** Canonical serde structs in `contracts.rs` (camelCase on the wire);
a hand-maintained TypeScript mirror in `src/lib/types.ts`. Bodies travel as typed
JSON; open-ended fields (input/output JSON Schemas) travel as `serde_json::Value`
and are validated with the `jsonschema` crate (JSON Schema 2020-12).

**Consequences.** No codegen dependency for MVP. The two definitions must be kept
in sync by hand — a future milestone can generate the TS types from the Rust
structs. Validation lives server-side (Rust), so the UI is never the authority.

## ADR-003 — Drafts, versions and dependency pinning

**Context.** The spec requires immutable published snapshots stored separately
from mutable drafts, with every transitive dependency pinned at publish.

**Decision.** Three tables: `resources` (identity), `drafts` (mutable body +
`revision`), `resource_versions` (immutable, content-hashed snapshot). Publish
is transactional: validate → resolve+pin dependencies → canonicalize → hash →
insert version + `dependency_refs` → mark published → consume the draft. Minor
version auto-bump; first publish is `1.0.0`.

**Consequences.** Editing a published resource returns its latest body at
`revision 0`; the first save creates a new draft (matching "editing a published
agent creates or resumes a draft"). Canonical hashing relies on `serde_json`'s
ordered maps for deterministic output. Unsatisfied dependencies block publish
with field-pathed errors.

## ADR-004 — Optimistic concurrency on draft save

**Context.** The spec calls for save with optimistic concurrency and a 409 on
conflict that preserves local input.

**Decision.** `save_draft(id, expectedRevision, body)` updates only when the
stored revision matches, returning a `Conflict` error otherwise. The frontend
`useDraft` hook surfaces the conflict and keeps the user's local body.

**Consequences.** `revision 0` is the sentinel for "no draft persisted yet"
(editing a published resource); the first save inserts at revision 1 and enables
debounced autosave thereafter.

## ADR-005 — Theming via CSS tokens only

**Context.** The spec requires a token-based theme and forbids hard-coding theme
values in components so a light theme can be added by substitution.

**Decision.** All colors, type, spacing and layout rails live in
`src/styles/tokens.css` as CSS custom properties; components reference `var(--…)`
exclusively.

**Consequences.** A light theme is a token swap. The spec's dark palette (Canvas
`#111620`, Accent `#B7AAFF`, …) is encoded once.

## ADR-006 — Deterministic run loop with a model "next action" port

**Context.** The spec's harness is a deterministic coordinator: the model
proposes actions, the harness validates, authorizes and executes them, checking
cancellation and budgets on every transition.

**Decision.** The run loop (`runtime/mod.rs`) owns all control flow. The model is
reached only through `next_action`, which returns either a tool call or a final
answer plus token usage. The `FakeModel` is fully deterministic; the tool gateway
validates arguments and refuses protected operations before any adapter runs.
Budgets (turns/tool-calls/tokens/wall-time) and a `RunControl` cancel flag are
checked at the top of each loop iteration. Output is validated against the agent
schema; failures trigger bounded repair within the shared retry limit, then a
typed terminal failure — never a false success.

**Consequences.** Runs are reproducible in CI without credentials. Real providers
plug in behind the same `next_action` boundary (Milestone 3) without touching the
loop. The approval flow is detected at the gateway (protected ops are denied for
now) but suspend/resume is deferred to Milestone 3.

## ADR-007 — Events: persist-then-emit with monotonic sequence

**Context.** The spec streams run events over SSE with monotonically increasing
sequence IDs, durable storage and reconnect; the UI dedupes by run id + sequence
and treats a closed stream as non-authoritative.

**Decision.** Every event is written to `run_events` with a per-run `seq` (unique
constraint) and then pushed to an optional emitter — the Tauri app handle in
production, `None` in tests. The UI (`useRun`) loads persisted events first, then
subscribes, deduping by `seq`, and rehydrates the final record from the store on
a terminal `run.status` event.

**Consequences.** Swapping the Tauri event bus for SSE later is an emitter change,
not a loop change. Headless tests assert the exact persisted trace. A dropped or
closed stream never loses or duplicates visible events.

## ADR-008 — Workflow runs reuse the run table; engine is a topological coordinator

**Context.** Workflows compose agents and control-flow nodes; the spec wants
per-node traces, child agent runs, and branch/join semantics with no cycles for
MVP.

**Decision.** Workflow runs are rows in the same `runs` table with `kind =
'workflow'`; each agent node spawns a child agent run (`parent_run_id`,
`node_id`) through the *same* `execute_run` harness, so per-node traces are just
ordinary runs. The engine compiles the graph (unique ids, one entry, reachable
output, valid ports, branch-only-from-condition, no cycles), then walks nodes in
topological order, assembling each node's input from its *active* incoming edges.
A condition activates exactly one labelled branch; a node whose incoming edges
are all inactive is skipped; a node fed by several edges proceeds on whichever
predecessors are active — so a join tolerates a skipped branch.

**Consequences.** One harness, one event bus, one trace viewer serve both agents
and workflows. Type-compatibility of mapped edges is checked with resolved agent
schemas at validate + publish, and agent versions are pinned at publish. Bounded
parallelism is modelled but MVP executes ready nodes in deterministic
topological order; true concurrency is a later optimization behind
`maxConcurrency`.

## ADR-009 — Default-deny guardrails and conservative redaction

**Context.** The spec makes the API/harness — not the UI — the security
boundary: default-deny permissions, path/egress isolation, secrets out of
prompts and logs, and non-replayable approvals.

**Decision.** A `policy` module canonicalizes paths lexically and rejects
traversal/absolute escapes, and enforces an egress allowlist (default deny).
Secrets live in the OS keychain; only references are stored, and a conservative
redactor masks sensitive-looking keys and exact secret values in every persisted
event and error. Approvals bind to one invocation (run + tool + args hash) with
an expiry and cannot be re-decided once settled. All storage queries are scoped
to the workspace. The in-memory run-cancellation registry is pruned when a run
settles.

**Consequences.** The guarantees are testable headlessly (`tests/security.rs`,
`policy` unit tests) without network or credentials. Redaction is value-level and
conservative by design: it protects traces/exports, not the agent's legitimate
output of user-supplied data. Real filesystem/network adapters plug into the same
policy checks when they land.

## ADR-010 — Provider-neutral conversation state enables real tool-calling

**Context.** Real providers (Anthropic, OpenAI) need the full threaded message
history — assistant `tool_use` turns paired with `tool_result`s by id — to do
multi-turn tool calling. The original loop passed the model only the last tool
result, which was enough for the fake adapter but not for real ones.

**Decision.** The run loop maintains a provider-neutral `Conversation`
(`conversation.rs`): the initial input, then ordered `Assistant` /
`ToolResults` / `RepairFeedback` turns. `ModelDecision::ToolCalls` carries a list
of calls with provider-assigned ids, so the loop can execute several per turn,
emit per-call `tool.requested`/`tool.completed` events, and thread the results
back. Each adapter translates the conversation to its own wire format; the fake
adapter derives its state (tool-call count, repairing) from the same structure.
Model selection is by the profile's `provider`; an unknown provider or a real
provider with no credential fails with a typed error — never a silent fake
fallback.

**Consequences.** The wire mapping (request builders + response parsers) is pure
and unit-tested with canned fixtures (`providers.rs` tests), so the risky part is
covered without network. Live API round-trips remain credential-gated and out of
CI, verified via a `test_model_connection` command / **Test connection** button.
Structured output is coaxed via the output schema in the system prompt (+ OpenAI
`response_format: json_object`) and validated by the same evaluator pipeline as
the fake path, so repair works identically across providers.
