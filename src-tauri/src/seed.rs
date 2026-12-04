//! First-run seed data.
//!
//! Creates the starter resources shown in the spec mockups — a published fake
//! model profile, a read tool and an extraction skill, plus a "Document Analyst"
//! agent left as an editable draft — so the studio is usable out of the box and
//! publishing the agent demonstrates dependency pinning end to end.

use crate::contracts::ResourceKind;
use crate::error::AppResult;
use crate::registry;
use serde_json::{json, Value};
use sqlx::SqlitePool;

pub async fn seed_if_empty(pool: &SqlitePool) -> AppResult<()> {
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM resources")
        .fetch_one(pool)
        .await?;
    if count > 0 {
        return Ok(());
    }

    // 1. Model profile (published).
    let (model_id, model_ver) = create_and_publish(
        pool,
        ResourceKind::Model,
        "Default LLM",
        |body| {
            set(body, "modelId", json!("fake-structured"));
            set(body, "description", json!("Deterministic fake adapter for local development and tests."));
        },
    )
    .await?;

    // 2. Read tool (published).
    let (tool_id, tool_ver) = create_and_publish(
        pool,
        ResourceKind::Tool,
        "read_document",
        |body| {
            set(body, "description", json!("Read a document by id and return its text."));
            set(body, "operation", json!("read"));
            set(body, "adapter", json!("local"));
            set(body, "adapterRef", json!("local.read_document"));
            set(
                body,
                "inputSchema",
                json!({
                    "type": "object",
                    "required": ["documentId"],
                    "properties": { "documentId": { "type": "string" } },
                    "additionalProperties": false
                }),
            );
        },
    )
    .await?;

    // 3. Extraction skill (published), requiring the read tool capability.
    let (skill_id, skill_ver) = create_and_publish(
        pool,
        ResourceKind::Skill,
        "Information extraction",
        |body| {
            set(body, "description", json!("Extract source-grounded facts."));
            set(body, "activation", json!("on_demand"));
            set(
                body,
                "instructions",
                json!("# Information extraction\n\nExtract source-grounded facts.\n\n## Procedure\n1. Read the supplied material.\n2. Identify claims and entities.\n3. Preserve source references.\n4. Return only supported facts.\n\n## Output\nUse the configured output schema.\n"),
            );
            set(body, "requiredTools", json!([tool_id]));
        },
    )
    .await?;

    // 4. Source-coverage evaluator (published, advisory): findings non-empty.
    let (eval_id, eval_ver) = create_and_publish(
        pool,
        ResourceKind::Evaluator,
        "Source coverage",
        |body| {
            set(body, "description", json!("Require at least one source-grounded finding."));
            set(body, "type", json!("rule"));
            set(body, "config", json!({ "checks": [{ "kind": "minItems", "path": "/findings", "min": 1 }] }));
        },
    )
    .await?;

    // 5. Knowledge source (published).
    let (knowledge_id, knowledge_ver) = create_and_publish(
        pool,
        ResourceKind::Knowledge,
        "Company facts",
        |body| {
            set(body, "description", json!("Reference facts about the company."));
            set(
                body,
                "content",
                json!("The company was founded in 2021 and is headquartered in Denver.\n\nQ3 revenue grew 12% year over year, driven by enterprise renewals.\n\nThe flagship product is an AI agent platform used by 400 teams."),
            );
        },
    )
    .await?;

    // 6. Document Analyst agent (draft): uses model, an always-on skill, a tool,
    //    an evaluator and a knowledge source.
    let agent = registry::create(pool, ResourceKind::Agent, "Document Analyst").await?;
    let mut body = agent.body.clone();
    set(&mut body, "description", json!("Analyze documents and return structured findings with citations."));
    set(&mut body, "objective", json!("Analyze source documents and return findings with citations."));
    set(&mut body, "tags", json!(["research", "documents"]));
    set(&mut body, "instructions", json!("Analyze the document referenced by {{documentId}}. Return only facts supported by the source, each with a citation.\n"));
    set(&mut body, "model", json!({ "profileId": model_id, "version": model_ver }));
    set(&mut body, "skills", json!([{ "id": skill_id, "version": skill_ver, "activation": "always" }]));
    set(
        &mut body,
        "tools",
        json!([{ "id": tool_id, "version": tool_ver, "scopes": ["workspace:read"], "approval": "never" }]),
    );
    set(&mut body, "evaluators", json!([{ "id": eval_id, "version": eval_ver, "blocking": false }]));
    set(&mut body, "context", json!({ "sources": [{ "id": knowledge_id, "version": knowledge_ver }], "maxRetrievedChunks": 6 }));
    set(&mut body, "inputSchema", json!({ "type": "object", "required": ["documentId"], "properties": { "documentId": { "type": "string" } }, "additionalProperties": false }));
    set(&mut body, "outputSchema", json!({ "type": "object", "required": ["findings"], "properties": { "findings": { "type": "array", "items": { "type": "string" } } }, "additionalProperties": false }));
    registry::save_draft(pool, &agent.id, agent.revision, body).await?;

    // 7. Summarizer agent (published) — tool-free, chainable in workflows.
    let (summarizer_id, summarizer_ver) = create_and_publish(pool, ResourceKind::Agent, "Summarizer", |body| {
        set(body, "objective", json!("Summarize input text into a short summary."));
        set(body, "instructions", json!("Summarize the provided text."));
        set(body, "model", json!({ "profileId": model_id, "version": model_ver }));
        set(body, "inputSchema", json!({ "type": "object", "required": ["text"], "properties": { "text": { "type": "string" } }, "additionalProperties": true }));
        set(body, "outputSchema", json!({ "type": "object", "required": ["summary"], "properties": { "summary": { "type": "string" } }, "additionalProperties": true }));
    })
    .await?;

    // 8. Research pipeline workflow (draft): input → Summarizer → output.
    let wf = registry::create(pool, ResourceKind::Workflow, "Research pipeline").await?;
    let mut wf_body = wf.body.clone();
    set(&mut wf_body, "description", json!("Summarize incoming text."));
    set(&mut wf_body, "inputSchema", json!({ "type": "object", "properties": { "text": { "type": "string" } }, "additionalProperties": true }));
    set(&mut wf_body, "outputSchema", json!({ "type": "object", "additionalProperties": true }));
    set(
        &mut wf_body,
        "nodes",
        json!([
            { "id": "input", "type": "input", "label": "Input", "position": { "x": 60, "y": 80 } },
            { "id": "summarize", "type": "agent", "label": "Summarize", "agent": { "id": summarizer_id, "version": summarizer_ver }, "position": { "x": 320, "y": 80 } },
            { "id": "output", "type": "output", "label": "Output", "position": { "x": 580, "y": 80 } }
        ]),
    );
    set(
        &mut wf_body,
        "edges",
        json!([
            { "id": "e1", "from": { "nodeId": "input", "path": "/text" }, "to": { "nodeId": "summarize", "port": "text" } },
            { "id": "e2", "from": { "nodeId": "summarize" }, "to": { "nodeId": "output" } }
        ]),
    );
    registry::save_draft(pool, &wf.id, wf.revision, wf_body).await?;

    Ok(())
}

/// Create a draft, apply a body mutator, save and publish it. Returns (id, version).
async fn create_and_publish(
    pool: &SqlitePool,
    kind: ResourceKind,
    name: &str,
    mutate: impl FnOnce(&mut Value),
) -> AppResult<(String, String)> {
    let draft = registry::create(pool, kind, name).await?;
    let mut body = draft.body.clone();
    mutate(&mut body);
    registry::save_draft(pool, &draft.id, draft.revision, body).await?;
    let published = registry::publish(pool, &draft.id).await?;
    Ok((draft.id, published.version))
}

fn set(body: &mut Value, key: &str, value: Value) {
    if let Some(obj) = body.as_object_mut() {
        obj.insert(key.to_string(), value);
    }
}
