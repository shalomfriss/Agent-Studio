//! Starter bodies for newly created resources.
//!
//! These encode the spec's proposed starter defaults (page 5): adaptive mode,
//! working memory only, 8 model turns, 12 tool calls, 2 retries, 120s wall time,
//! no side effects without approval, no unrestricted filesystem/network.

use crate::contracts::ResourceKind;
use serde_json::{json, Value};

/// Build a blank-but-valid draft body for a new resource of `kind`.
pub fn blank_body(kind: ResourceKind, id: &str, name: &str, slug: &str) -> Value {
    match kind {
        ResourceKind::Agent => agent(id, name, slug),
        ResourceKind::Skill => skill(id, name, slug),
        ResourceKind::Tool => tool(id, name, slug),
        ResourceKind::Mcp => mcp(id, name, slug),
        ResourceKind::Model => model(id, name, slug),
        ResourceKind::Evaluator => evaluator(id, name, slug),
        ResourceKind::Workflow => workflow(id, name, slug),
        ResourceKind::Knowledge => knowledge(id, name, slug),
    }
}

fn knowledge(id: &str, name: &str, slug: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "slug": slug,
        "description": "",
        "content": "",
        "tags": []
    })
}

fn workflow(id: &str, name: &str, slug: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "slug": slug,
        "description": "",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": true },
        "outputSchema": { "type": "object", "properties": {}, "additionalProperties": true },
        "nodes": [
            { "id": "input", "type": "input", "label": "Input", "position": { "x": 40, "y": 40 } },
            { "id": "output", "type": "output", "label": "Output", "position": { "x": 40, "y": 320 } }
        ],
        "edges": [],
        "maxConcurrency": 4
    })
}

fn evaluator(id: &str, name: &str, slug: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "slug": slug,
        "description": "",
        "type": "rule",
        "config": { "checks": [] },
        "threshold": 0.5,
        "rubric": ""
    })
}

fn agent(id: &str, name: &str, slug: &str) -> Value {
    json!({
        "schemaVersion": 1,
        "id": id,
        "name": name,
        "slug": slug,
        "description": "",
        "objective": "",
        "tags": [],
        "icon": null,
        "model": { "profileId": "", "version": null },
        "instructions": "",
        "skills": [],
        "tools": [],
        "context": { "sources": [], "maxRetrievedChunks": 6 },
        "memory": { "working": true, "persistent": false },
        "inputSchema": {
            "type": "object",
            "properties": { "text": { "type": "string" } },
            "additionalProperties": true
        },
        "outputSchema": {
            "type": "object",
            "properties": { "text": { "type": "string" } },
            "additionalProperties": true
        },
        "outputMode": "structured",
        "execution": {
            "mode": "adaptive",
            "maxTurns": 8,
            "maxToolCalls": 12,
            "maxRetries": 2,
            "timeoutMs": 120000,
            "maxInputTokens": 16000,
            "maxOutputTokens": 2000,
            "streaming": false
        },
        "policy": {
            "networkAllowlist": [],
            "filesystemRoots": [],
            "sideEffects": "approval_required",
            "secretRefs": []
        },
        "evaluators": [],
        "retentionDays": 30
    })
}

fn skill(id: &str, name: &str, slug: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "slug": slug,
        "description": "",
        "instructions": format!("# {name}\n\nDescribe what to do.\n\n## Procedure\n1. \n\n## Output\nUse the configured output schema.\n"),
        "activation": "on_demand",
        "tags": [],
        "dependencies": [],
        "requiredTools": [],
        "resources": []
    })
}

fn tool(id: &str, name: &str, slug: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "slug": slug,
        "description": "",
        "inputSchema": {
            "type": "object",
            "properties": {},
            "additionalProperties": false
        },
        "outputSchema": null,
        "adapter": "local",
        "adapterRef": "",
        "operation": "read",
        "scopes": [],
        "timeoutMs": 30000,
        "idempotent": true,
        "files": []
    })
}

fn mcp(id: &str, name: &str, slug: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "slug": slug,
        "description": "",
        "transport": "stdio",
        "command": "",
        "args": [],
        "url": "",
        "env": [],
        "enabled": true
    })
}

fn model(id: &str, name: &str, slug: &str) -> Value {
    json!({
        "id": id,
        "name": name,
        "slug": slug,
        "description": "",
        "provider": "fake",
        "modelId": "",
        "endpointRef": null,
        "credentialRef": null,
        "capabilities": {
            "tools": true,
            "structuredOutput": true,
            "streaming": true,
            "reasoning": false
        },
        "contextLimit": 200000,
        "defaultTemperature": null
    })
}
