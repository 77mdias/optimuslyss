//! MCP servers (EST-05; M2 plan §6). One registry; one process per agent and
//! server (D-10), started on demand and stopped after 10 minutes idle.

use oly_domain::events::McpLogLine;
use oly_domain::policy::{IsolationStatus, McpState};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::{ApiError, CallContext, Empty};

#[cfg(test)]
pub(crate) const PENDING: &[&str] = &[
    "mcp.list",
    "mcp.add",
    "mcp.update",
    "mcp.remove",
    "mcp.start",
    "mcp.stop",
    "mcp.logs",
    "mcp.tools",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum McpTransport {
    /// A program on this computer, under the same sandbox as `shell_run` (A-13).
    Stdio,
    /// Streamable HTTP; `https`, or `http` only on loopback.
    Http,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "snake_case")]
pub enum McpStartMode {
    /// When an agent needs it; stops after 10 minutes without use (default).
    OnDemand,
    /// One process per agent using it, at app start (costs memory per agent).
    Always,
}

/// A stored secret shown by name only (`••••` + last 4).
#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct SecretName {
    pub name: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpServer {
    pub id: String,
    /// `^[a-zA-Z0-9_-]{1,40}$`, unique; tools reach the model as `mcp__<name>__<tool>`.
    pub name: String,
    pub transport: McpTransport,
    /// Stdio: the program, without arguments.
    pub command: Option<String>,
    pub args: Vec<String>,
    /// HTTP: scheme, host and path only (never the query).
    pub url: Option<String>,
    pub env: Vec<SecretName>,
    pub headers: Vec<SecretName>,
    pub start: McpStartMode,
    /// Stdio processes get TCP 443 only when this is on (A-13).
    pub uses_network: bool,
    /// Worst state of its processes, or the remote check.
    pub state: McpState,
    pub attempt: Option<u32>,
    pub last_error: Option<crate::ApiError>,
    /// Running processes (one per agent, plus the probe).
    pub processes: u32,
    /// Summed resident memory of its processes (shown apart, SRS §12.2).
    pub memory_mb: Option<u32>,
    /// Last known tool list.
    pub tools_count: Option<u32>,
    pub tools_listed_at: Option<String>,
    pub agent_ids: Vec<String>,
    /// Stdio only.
    pub isolation: Option<IsolationStatus>,
    /// `unpinned_package` (`npx`/`uvx`/`pipx run` without a version, A-13).
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpServerList {
    pub servers: Vec<McpServer>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpServerRef {
    pub server_id: String,
}

/// Every value is a secret: encrypted with the server's command or URL in the
/// AAD (A-14), passed to the process only in its environment or as an HTTP
/// header, never in `args` nor in a query. `Debug` never shows `value`
/// (same rule as `AddApiKeyParams`).
#[derive(Clone, Serialize, Deserialize, Type)]
pub struct SecretEntry {
    pub name: String,
    pub value: String,
}

impl std::fmt::Debug for SecretEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretEntry")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

/// `value: None` keeps the stored one. Changing the command, the arguments or
/// the URL requires every value again (they are bound to it, A-14).
#[derive(Clone, Serialize, Deserialize, Type)]
pub struct SecretPatch {
    pub name: String,
    pub value: Option<String>,
}

impl std::fmt::Debug for SecretPatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretPatch")
            .field("name", &self.name)
            .field("replaces", &self.value.is_some())
            .finish_non_exhaustive()
    }
}

/// ★: the native dialog shows the whole command line or the URL. Stdio: saves,
/// then starts the probe. HTTP: tests first and saves only if it answers.
#[derive(Clone, Serialize, Deserialize, Type)]
pub struct McpAddParams {
    pub name: String,
    pub transport: McpTransport,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub env: Vec<SecretEntry>,
    pub headers: Vec<SecretEntry>,
    pub start: McpStartMode,
    pub uses_network: bool,
}

/// Secret values out; names and the rest are not secrets.
impl std::fmt::Debug for McpAddParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpAddParams")
            .field("name", &self.name)
            .field("transport", &self.transport)
            .field("command", &self.command)
            .field("url_set", &self.url.is_some())
            .field("env", &self.env)
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}

/// ★ when the command, arguments, URL, environment or headers change. Saving
/// restarts the running processes.
#[derive(Clone, Serialize, Deserialize, Type)]
pub struct McpUpdateParams {
    pub server_id: String,
    pub name: String,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub env: Vec<SecretPatch>,
    pub headers: Vec<SecretPatch>,
    pub start: McpStartMode,
    pub uses_network: bool,
}

impl std::fmt::Debug for McpUpdateParams {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpUpdateParams")
            .field("server_id", &self.server_id)
            .field("name", &self.name)
            .field("command", &self.command)
            .field("url_set", &self.url.is_some())
            .field("env", &self.env)
            .field("headers", &self.headers)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpLogsParams {
    pub server_id: String,
    /// Lines before this `seq`; `None` for the newest.
    pub before_seq: Option<u32>,
    /// Default 200, max 1,000 (the ring keeps 1,000 lines and at most 256 KiB).
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpLogPage {
    /// Oldest first.
    pub lines: Vec<McpLogLine>,
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpTool {
    /// Name on the server (the model sees `mcp__<server>__<name>`).
    pub name: String,
    /// Untrusted text from the server, at most 2 KiB; show as plain text.
    pub description: String,
    /// The server's own hints (untrusted, display only: "⚠ escreve").
    pub writes: bool,
    pub destructive: bool,
    /// SHA-256 of the definition (name, description, input schema, hints) as
    /// listed. Allowing the tool for an agent sends it back (A-16).
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Type)]
pub struct McpToolList {
    pub server_id: String,
    /// Last known list; empty if never listed.
    pub tools: Vec<McpTool>,
    pub listed_at: Option<String>,
}

/// `mcp.list`.
pub async fn mcp_list(_ctx: &CallContext, _p: Empty) -> Result<McpServerList, ApiError> {
    Err(ApiError::not_implemented())
}

/// `mcp.add` ★.
pub async fn mcp_add(_ctx: &CallContext, _p: McpAddParams) -> Result<McpServer, ApiError> {
    Err(ApiError::not_implemented())
}

/// `mcp.update` ★.
pub async fn mcp_update(_ctx: &CallContext, _p: McpUpdateParams) -> Result<McpServer, ApiError> {
    Err(ApiError::not_implemented())
}

/// `mcp.remove`: stops its processes, unlinks it from every agent and deletes
/// its secrets.
pub async fn mcp_remove(_ctx: &CallContext, _p: McpServerRef) -> Result<Empty, ApiError> {
    Err(ApiError::not_implemented())
}

/// `mcp.start`: stdio starts the probe (no agent folders, own state folder) to
/// list tools and show the log; HTTP runs the connection test.
pub async fn mcp_start(_ctx: &CallContext, _p: McpServerRef) -> Result<McpServer, ApiError> {
    Err(ApiError::not_implemented())
}

/// `mcp.stop`: every process of the server.
pub async fn mcp_stop(_ctx: &CallContext, _p: McpServerRef) -> Result<McpServer, ApiError> {
    Err(ApiError::not_implemented())
}

/// `mcp.logs`.
pub async fn mcp_logs(_ctx: &CallContext, _p: McpLogsParams) -> Result<McpLogPage, ApiError> {
    Err(ApiError::not_implemented())
}

/// `mcp.tools`.
pub async fn mcp_tools(_ctx: &CallContext, _p: McpServerRef) -> Result<McpToolList, ApiError> {
    Err(ApiError::not_implemented())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_secret_values() {
        let secret = "canary-mcp-secret";
        let entry = SecretEntry {
            name: "GITHUB_TOKEN".into(),
            value: secret.into(),
        };
        let add = McpAddParams {
            name: "github".into(),
            transport: McpTransport::Http,
            command: None,
            args: vec![],
            url: Some(format!("https://example.com/mcp?k={secret}")),
            env: vec![entry.clone()],
            headers: vec![entry],
            start: McpStartMode::OnDemand,
            uses_network: true,
        };
        let patch = SecretPatch {
            name: "Authorization".into(),
            value: Some(secret.into()),
        };
        let update = McpUpdateParams {
            server_id: "mcp_1".into(),
            name: "github".into(),
            command: None,
            args: vec![],
            url: None,
            env: vec![patch.clone()],
            headers: vec![patch],
            start: McpStartMode::OnDemand,
            uses_network: true,
        };
        let out = format!("{add:?} {update:?}");
        assert!(!out.contains(secret), "{out}");
        assert!(out.contains("GITHUB_TOKEN") && out.contains("Authorization"));
    }
}
