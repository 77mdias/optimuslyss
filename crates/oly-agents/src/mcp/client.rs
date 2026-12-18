//! The MCP client side of one session: what we tell the server (no sampling,
//! no elicitation, roots = the agent's folders), how its tool list becomes
//! [`McpToolDef`]s (A-16 limits and hash) and how a result reaches the model.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rmcp::ClientHandler;
use rmcp::model::{
    CallToolResult, ClientCapabilities, ClientConfig, ContentBlock, ErrorData, Implementation,
    ResourceContents, Tool,
};
use rmcp::service::{NotificationContext, RequestContext, RoleClient};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::McpToolDef;

/// Description of one tool, in bytes (plan §6.3).
pub const DESCRIPTION_MAX: usize = 2 * 1024;
/// Input schema of one tool, serialized, in bytes (plan §6.3).
pub const SCHEMA_MAX: usize = 16 * 1024;

#[derive(Clone)]
pub(crate) struct Handler {
    /// `file://` URIs of the agent's granted folders (empty for the probe).
    pub roots: Vec<String>,
    /// Set by `notifications/tools/list_changed`: list again before the next use.
    pub stale: Arc<AtomicBool>,
}

impl ClientHandler for Handler {
    fn get_info(&self) -> ClientConfig {
        // Roots only: no sampling and no elicitation (plan §6.1, A-16), so the
        // server's `sampling/createMessage` gets "method not found".
        let mut caps = ClientCapabilities::default();
        #[allow(deprecated)] // roots: deprecated by SEP-2577, still what servers ask
        {
            caps.roots = Some(rmcp::model::RootsCapabilities::default());
        }
        ClientConfig::new(
            caps,
            Implementation::new("optimuslyss", env!("CARGO_PKG_VERSION")),
        )
    }

    #[allow(deprecated)] // roots/list: deprecated by SEP-2577, still what servers ask
    async fn list_roots(
        &self,
        _: RequestContext<RoleClient>,
    ) -> Result<rmcp::model::ListRootsResult, ErrorData> {
        Ok(rmcp::model::ListRootsResult::new(
            self.roots.iter().map(rmcp::model::Root::new).collect(),
        ))
    }

    async fn on_tool_list_changed(&self, _: NotificationContext<RoleClient>) {
        self.stale.store(true, Ordering::SeqCst);
    }
}

/// `file://` URI of an absolute path; bytes outside the unreserved set and `/`
/// are percent-encoded.
pub(crate) fn file_uri(path: &std::path::Path) -> String {
    let mut uri = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            uri.push(b as char);
        } else {
            uri.push_str(&format!("%{b:02X}"));
        }
    }
    uri
}

/// Why a listed tool was left out (logged on the server's log).
pub(crate) fn rejected(tool: &Tool) -> Option<&'static str> {
    let name = tool.name.as_ref();
    let name_ok = !name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if !name_ok {
        return Some("invalid name");
    }
    if tool.description.as_deref().unwrap_or("").len() > DESCRIPTION_MAX {
        return Some("description over 2 KiB");
    }
    if serde_json::to_vec(&tool.input_schema).map_or(usize::MAX, |v| v.len()) > SCHEMA_MAX {
        return Some("input schema over 16 KiB");
    }
    None
}

/// The definition the model and the user see, with the SHA-256 of name,
/// description, input schema and annotations (A-16): any change to them
/// changes the hash and turns the tool off until the user allows it again.
pub(crate) fn tool_def(tool: &Tool) -> McpToolDef {
    let description = tool.description.as_deref().unwrap_or("").to_owned();
    let input_schema = Value::Object((*tool.input_schema).clone());
    let annotations = serde_json::to_value(&tool.annotations).unwrap_or(Value::Null);
    let read_only = tool
        .annotations
        .as_ref()
        .and_then(|a| a.read_only_hint)
        .unwrap_or(false);
    let destructive = tool
        .annotations
        .as_ref()
        .and_then(|a| a.destructive_hint)
        .unwrap_or(true);
    let hashed = serde_json::json!({
        "name": tool.name,
        "description": description,
        "input_schema": input_schema,
        "annotations": annotations,
    });
    let sha256 = Sha256::digest(canonical(&hashed).as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    McpToolDef {
        name: tool.name.to_string(),
        description,
        input_schema,
        writes: !read_only,
        // MCP defaults: a tool that writes is destructive unless it says not.
        destructive: !read_only && destructive,
        sha256,
    }
}

/// JSON with object keys sorted at every level, so the hash does not depend on
/// the order the server sent them in (or on serde_json's `preserve_order`).
pub(crate) fn canonical(v: &Value) -> String {
    match v {
        Value::Object(map) => {
            let mut keys: Vec<_> = map.keys().collect();
            keys.sort();
            let fields: Vec<String> = keys
                .into_iter()
                .map(|k| format!("{}:{}", Value::String(k.clone()), canonical(&map[k])))
                .collect();
            format!("{{{}}}", fields.join(","))
        }
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(canonical).collect();
            format!("[{}]", items.join(","))
        }
        other => other.to_string(),
    }
}

/// The result as text for the model: text blocks as they are, other blocks as
/// a short placeholder, structured content when there is no block.
pub(crate) fn result_text(result: &CallToolResult) -> String {
    let mut parts: Vec<String> = Vec::new();
    for block in &result.content {
        parts.push(match block {
            ContentBlock::Text(t) => t.text.clone(),
            ContentBlock::Image(i) => format!("[image {}]", i.mime_type),
            ContentBlock::Audio(a) => format!("[audio {}]", a.mime_type),
            ContentBlock::Resource(r) => match &r.resource {
                ResourceContents::TextResourceContents { uri, text, .. } => {
                    format!("[resource {uri}]\n{text}")
                }
                ResourceContents::BlobResourceContents { uri, .. } => format!("[resource {uri}]"),
                #[allow(unreachable_patterns)]
                _ => "[resource]".to_owned(),
            },
            ContentBlock::ResourceLink(l) => format!("[resource link {}]", l.uri),
            #[allow(unreachable_patterns)]
            _ => "[unsupported content]".to_owned(),
        });
    }
    if parts.is_empty()
        && let Some(s) = &result.structured_content
    {
        parts.push(s.to_string());
    }
    parts.join("\n")
}
