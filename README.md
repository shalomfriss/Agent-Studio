# Agent Studio

A universal, composable AI agent builder and execution harness — a desktop IDE
for defining reusable AI agents, testing them in a harness, and composing them
into typed workflows.

Built with **Tauri 2** (Rust backend) + **React 18 / TypeScript** (webview UI)
and **SQLite** for local storage. Ships as a single self-contained binary — no
Node runtime, no external services.

> **Status — Milestones 1–5 complete (MVP).** The full MVP is implemented end to
> end: resource registry + editors, the single-agent run harness, approvals,
> evaluators, streaming, secrets, the visual workflow designer, and the security/
> accessibility/packaging hardening pass. See the [Roadmap](#roadmap) and
> [Testing](#testing).

---

## Architecture

The spec's reference architecture is a thin UI, a typed control plane and an
isolated execution runtime. On Tauri that maps to:

```
┌───────────────────────────────────────────────┐
│  Studio UI  (React / TS, src/)                 │
│  shell · registry lists · sectioned editors    │
└──────────────┬────────────────────────────────┘
               │  invoke() / events  (Tauri IPC)
┌──────────────▼────────────────────────────────┐
│  Control plane  (Rust, src-tauri/src/)         │
│  commands → registry → repository → SQLite     │
│  contracts · JSON-Schema validation · versioning│
└────────────────────────────────────────────────┘
```

- **One canonical contract.** `AgentDefinition` (and `Skill`, `Tool`,
  `ModelProfile`, …) are defined once in `src-tauri/src/contracts.rs` and
  mirrored in `src/lib/types.ts`. The same shape backs the form, storage, IPC
  and (later) runtime compilation. Field names are camelCase on the wire to
  match the spec's manifest JSON.
- **Drafts vs. versions.** A `resource` is a stable identity. A `draft` is its
  mutable body with an optimistic-concurrency `revision`. A `resource_version`
  is an immutable, content-hashed published snapshot. Publishing pins every
  transitive dependency in `dependency_refs`.
- **The UI is not the security boundary.** All validation, dependency
  resolution and (future) policy enforcement live in Rust.

See [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) for decisions and trade-offs.

## Project layout

```
src/                     React UI
  components/            Shell, EditorShell, RunView, UI primitives
  pages/                 Overview, ResourceList, editors, Playground, Executions
  lib/                   types, IPC client (api.ts), useDraft, useRun, toast
  styles/                design tokens + component CSS (dark theme)
src-tauri/               Rust backend
  src/contracts.rs       canonical data contracts
  src/registry/          CRUD, validation, publish, versioning, dependency pins
  src/runtime/           run loop, fake model, tool gateway, events, run store
  src/db.rs              sqlx pool + migrations
  src/commands.rs        Tauri command handlers (IPC surface)
  src/seed.rs            first-run starter resources
  migrations/            versioned SQL (0001 registry, 0002 runs)
  tests/registry.rs      registry tests (AC-01/02/03, concurrency, seed)
  tests/runtime.rs       harness tests (AC-04/05/06/07)
docs/                    architecture decisions
```

## Prerequisites

- **Node 18+** and **npm**
- **Rust 1.77+** via `rustup` (Tauri 2 requires it)
- Platform toolchain for Tauri (Xcode CLT on macOS)

## Getting started

```bash
npm install
npm run tauri dev      # launches the desktop app with hot-reload UI
```

On first launch the app creates its SQLite database in the OS app-data
directory and seeds a published **Default LLM** model, a **read_document** tool,
an **Information extraction** skill, and a **Document Analyst** agent draft — so
you can immediately open the agent, publish it, and watch dependency pinning +
versioning work.

### Build a release bundle

```bash
npm run tauri build
```

### Testing

```bash
npm run test:all     # Rust (harness + registry + workflow + security) + frontend
# or individually:
npm run test:rust    # cargo test with the clean native-build env
npm test             # frontend unit tests (vitest)
npm run build        # frontend typecheck + bundle
```

The Rust suite (39 tests) uses only the deterministic fake model and local tools
— **no credentials, no network** — so CI is reproducible. Coverage maps to the
spec's acceptance criteria plus the post-MVP features:

| Area | Tests |
|------|-------|
| Registry / versioning / pinning (AC-01/02/03) | `tests/registry.rs` |
| Run loop, budgets, cancellation, repair (AC-04/05/06/07) | `tests/runtime.rs` |
| Approvals, evaluators, streaming, redaction | `tests/runtime.rs` |
| Skills + knowledge loaded into run context | `tests/runtime.rs` |
| Workflow mapping, cycles, type-mismatch, branch/join (AC-08) | `tests/workflow.rs` |
| **Concurrent + sequential** fan-out/fan-in execution | `tests/workflow.rs` |
| Isolation, injection, approval-replay, reconnect (AC-09/10) | `tests/security.rs` |
| Artifacts (skill resource files) | `tests/artifacts.rs` |
| Provider request/response mapping, CLI prompt, path/egress policy | `src/*` unit tests |

### Using real providers (Claude / OpenAI / LiteLLM)

The default **fake** provider needs no setup. To use a real model:

1. **Settings → Secrets** — store your key in the OS keychain (e.g. a secret
   named `ANTHROPIC_API_KEY` or `OPENAI_API_KEY`).
2. **Models → New model** — set **Provider** to `anthropic` or `openai`, the
   **Model identifier** (e.g. `claude-opus-4-8`, `gpt-4o`), and the
   **Credential reference** to the secret name. Click **Test connection**.
3. Publish the profile and reference it from an agent.

**LiteLLM** — set Provider to `litellm` (or use the Providers → LiteLLM card) to
reach 100+ models through a LiteLLM proxy / any OpenAI-compatible endpoint. Set
the **API base URL** (default `http://localhost:4000`), a **Model identifier**
that is a LiteLLM model string (e.g. `anthropic/claude-opus-4-8`), and —
optionally — a gateway key. The full completion-parameter surface (temperature,
max tokens, top-p/k, penalties, stop, seed, response format, reasoning effort,
extra headers/params) is on the model profile's **Parameters** tab.

### Local MCP servers (tools for agents)

Agents can use tools from **Model Context Protocol** servers you define locally:

1. **MCP → New** — register a server. Local **stdio** servers are supported
   (a `command` + `args`; `env` names resolve from the keychain). Publish it.
2. **Agent → Tools & MCP → Attach MCP server** — attach the published server and
   choose an approval policy for its tools (default *never* = auto-allow; MCP
   tools can have side effects, so *on write* / *always* gate them).
3. Run the agent. At run time the harness connects to each attached server,
   discovers its tools (`tools/list`), and offers them to the model; a tool call
   runs `tools/call` on that server. Only local stdio servers run in this build
   (remote http/sse fail with a clear message). The stdio client is covered by
   `cargo test --test mcp -- --ignored`.

> MCP is also how you give agents **web access** — attach a fetch/browser MCP
> server (the built-in tools are local-only otherwise).

Both adapters support multi-turn **tool calling** (the run loop threads
`tool_use`/`tool_result` across turns) and coax structured output to the agent's
output schema. Keys live only in the keychain and are redacted from traces; a
real provider with no credential fails with a clear error — it never silently
falls back to the fake model. The wire-format mapping is unit-tested
(`providers.rs`), but live API calls are **credential-gated and not part of CI**,
so verify with your own key via **Test connection**.

### Reproducible demo (no credentials)

1. `npm install && npm run tauri dev`
2. The app seeds a published **Default LLM** (fake), **read_document** tool,
   **Information extraction** skill and **Source coverage** evaluator, plus a
   **Document Analyst** agent draft.
3. Open **Document Analyst → Test**, run with `{"documentId":"doc_123"}`, and
   watch the trace resolve the agent, call the tool, evaluate, and return
   validated `findings`.
4. **Publish** the agent, then build a **Workflow** that chains it and run it
   from the workflow playground to see per-node statuses on the live diagram.

### Environment note (this machine)

This workstation has a stray `CFLAGS=-I/include` and an older MacPorts `rustc`
ahead of rustup on `PATH`, which breaks the bundled-SQLite C compile. Two guards
handle it automatically:

- `npm run tauri …` routes through `scripts/tauri.sh`, which selects the rustup
  toolchain, clears the bad C flags and points at the macOS SDK.
- `src-tauri/.cargo/config.toml` clears `CFLAGS`/`CPPFLAGS` for direct `cargo`
  use (`cargo test`, `cargo check`).

If you run `cargo` directly and hit `'stdio.h' file not found`, prepend:
`export SDKROOT="$(xcrun --show-sdk-path)"`.

## What works today

**Registry & editors (Milestone 1)**
- Workspace shell: top bar, navigation rail, routed registry views.
- Registry lists with search, status filter, create, clone, archive.
- **Agent editor** with every spec section — General, Model, Instructions,
  Skills, Tools & MCP, Context & memory, Inputs & outputs, Execution,
  Guardrails, Evaluation — plus a live composition inspector.
- **Skill**, **Tool** and **Model** editors.
- Draft store with autosave-after-first-save (debounced, visible status),
  Cmd/Ctrl+S to save, inline field errors and section error indicators.
- Validation (required fields, JSON Schema 2020-12 checks, template-variable
  warnings) that blocks publish.
- Publish → immutable, content-hashed version; minor-version bump; dependency
  resolution and pinning; optimistic-concurrency conflict handling.

**Run harness (Milestone 2)**
- Deterministic **fake model adapter** (requests a tool, then returns
  schema-shaped output; a `forceRepair` hook exercises the repair path) and a
  **local read tool** — no credentials, fully reproducible.
- **Run loop** state machine: initialize + validate input, model turns, action
  gate, tool gateway, output validation, bounded repair, complete/fail.
- **Tool gateway**: validates args against the tool schema, enforces granted
  tools, and refuses protected (write/destructive) operations without an
  approval — the adapter never runs on a denied call.
- **Budgets** (turns, tool calls, input/output tokens, wall time) enforced by
  the harness, and **cancellation** that yields a terminal state.
- **Streaming trace**: events persist with a monotonic sequence and stream to
  the UI over the Tauri event bus; the view rehydrates from the store.
- **Playground** (editor → Test): run the current draft as a clearly-marked
  ephemeral snapshot, watch the live trace + budget, cancel, replay.
- **Executions** history with per-run trace review and replay (replay pins the
  original snapshot).

## Roadmap

| Milestone | Scope |
|-----------|-------|
| 1 ✅ | Registry + editors, validation, publish, versioning |
| 2 ✅ | Runtime slice: fake model + local read tool, agent run loop, budgets, traces, cancellation, playground, executions |
| 3 ✅ | Approvals (suspend/resume), evaluators (schema/rule/model-judge), streaming deltas, OS-keychain secrets + trace redaction, provider-adapter boundary (fake + credential-gated Anthropic) |
| 4 ✅ | Workflow designer: interactive **React Flow canvas** (drag nodes from a palette, connect ports to chain agents) + accessible node/edge list, compile/validate (cycles, ports, type-mismatch), **bounded-concurrency scheduler** (parallel waves, or sequential at maxConcurrency=1) with branch + join-over-skip, agent child-runs, per-node traces |

### Beyond the MVP milestones

- **Real providers**: API adapters (Claude, OpenAI) with multi-turn tool calling, **and local CLI providers** (`claude`, `codex`) that use your own CLI login — no key. Connect/set-default under **Providers**; the default provider runs every agent.
- **Skills + knowledge at run time**: an agent's always-on skills (SKILL.md + attached resource files) and attached knowledge sources are retrieved into the run context (as untrusted data) and reported on the trace (`context.assembled`).
- **Drag-and-drop skill resources**; **knowledge-source** editor; **concurrent or sequential** workflow execution.
- **Intuitive workflow canvas**: drag nodes from the palette, connect a node's right port to the next node's left port to chain output→input, mark one node **START** (runs first, prompts for input) and one **FINISH** (its output is the result), and delete nodes/connections (buttons or Delete key). The run input accepts **text, attached files, and URLs**, fed to the start node and chained onward.
| 5 ✅ | Hardening: path/egress policy, workspace isolation, prompt-injection + secret-redaction + approval-replay + reconnect tests, run-registry cleanup, accessibility (skip link, focus, labels, list-based graph alternative), packaging + reproducible demo |

**Post-MVP extension points** (explicitly out of scope, per the spec): marketplace/
multi-tenant sharing, remote sandbox pools, browser automation, drag-to-connect
canvas polish, distributed workflow execution, cycles/scheduling/event triggers,
and the Knowledge sources editor.

Unbuilt areas are shown in the UI as explicitly "later milestone" rather than as
non-functional placeholder controls.
