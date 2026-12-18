//! `mcp_servers` and `agent_mcp` (EST-05; plan §6). Secret values live in
//! `secrets`, bound to the command or URL (A-14); here only their ids.

use std::collections::BTreeMap;

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{from_json, to_json};

/// The server as configured. `transport` is `stdio` or `http`, `start_mode`
/// `on_demand` or `always` (checked by the schema).
#[derive(Debug, Clone, PartialEq)]
pub struct McpServerInput {
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    /// Variable name → `sec_…`.
    pub env_secret_ids: BTreeMap<String, String>,
    /// Header name → `sec_…`.
    pub header_secret_ids: BTreeMap<String, String>,
    pub start_mode: String,
    pub uses_network: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct McpServerRow {
    pub id: String,
    pub server: McpServerInput,
    /// Last `tools/list` as saved by [`set_tools`].
    pub tools: Option<serde_json::Value>,
    pub tools_listed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// One server of an agent. `tool_allow`: `None` = every tool, pinned on first
/// listing; else `{"<tool>": {"sha256", "allowed", "read_only"}}` (A-16).
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub server_id: String,
    pub tool_allow: Option<serde_json::Value>,
}

const COLUMNS: &str =
    "SELECT id, name, transport, command, args, url, env_secret_ids, header_secret_ids,
        start_mode, uses_network, tools, tools_listed_at, created_at, updated_at FROM mcp_servers";

fn row(r: &Row) -> rusqlite::Result<McpServerRow> {
    Ok(McpServerRow {
        id: r.get(0)?,
        server: McpServerInput {
            name: r.get(1)?,
            transport: r.get(2)?,
            command: r.get(3)?,
            args: from_json(4, &r.get::<_, String>(4)?)?,
            url: r.get(5)?,
            env_secret_ids: from_json(6, &r.get::<_, String>(6)?)?,
            header_secret_ids: from_json(7, &r.get::<_, String>(7)?)?,
            start_mode: r.get(8)?,
            uses_network: r.get(9)?,
        },
        tools: r
            .get::<_, Option<String>>(10)?
            .map(|t| from_json(10, &t))
            .transpose()?,
        tools_listed_at: r.get(11)?,
        created_at: r.get(12)?,
        updated_at: r.get(13)?,
    })
}

/// By name.
pub fn list(conn: &Connection) -> rusqlite::Result<Vec<McpServerRow>> {
    conn.prepare_cached(&[COLUMNS, " ORDER BY name"].concat())?
        .query_map([], row)?
        .collect()
}

pub fn get(conn: &Connection, id: &str) -> rusqlite::Result<Option<McpServerRow>> {
    conn.prepare_cached(&[COLUMNS, " WHERE id = ?1"].concat())?
        .query_row([id], row)
        .optional()
}

/// The name is unique (`mcp_name_taken` is a constraint error).
pub fn insert(conn: &Connection, id: &str, s: &McpServerInput) -> rusqlite::Result<()> {
    conn.execute(
        concat!(
            "INSERT INTO mcp_servers (id, name, transport, command, args, url, env_secret_ids,
                 header_secret_ids, start_mode, uses_network, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ",
            now!(),
            ", ",
            now!(),
            ")"
        ),
        params![
            id,
            s.name,
            s.transport,
            s.command,
            to_json(&s.args)?,
            s.url,
            to_json(&s.env_secret_ids)?,
            to_json(&s.header_secret_ids)?,
            s.start_mode,
            s.uses_network,
        ],
    )?;
    Ok(())
}

/// The whole configuration; the tool list stays. `false` if the id does not exist.
pub fn update(conn: &Connection, id: &str, s: &McpServerInput) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        concat!(
            "UPDATE mcp_servers SET name = ?2, transport = ?3, command = ?4, args = ?5, url = ?6,
                 env_secret_ids = ?7, header_secret_ids = ?8, start_mode = ?9, uses_network = ?10,
                 updated_at = ",
            now!(),
            " WHERE id = ?1"
        ),
        params![
            id,
            s.name,
            s.transport,
            s.command,
            to_json(&s.args)?,
            s.url,
            to_json(&s.env_secret_ids)?,
            to_json(&s.header_secret_ids)?,
            s.start_mode,
            s.uses_network,
        ],
    )? == 1)
}

/// Deletes the server, its agent bindings (cascade) and its secrets.
/// `false` if the id does not exist.
pub fn delete(conn: &Connection, id: &str) -> rusqlite::Result<bool> {
    let Some(s) = get(conn, id)? else {
        return Ok(false);
    };
    conn.execute("DELETE FROM mcp_servers WHERE id = ?1", [id])?;
    for sec in s
        .server
        .env_secret_ids
        .values()
        .chain(s.server.header_secret_ids.values())
    {
        super::secrets::delete(conn, sec)?;
    }
    Ok(true)
}

/// Saves the last `tools/list` and when it was listed. `false` if the id does not exist.
pub fn set_tools(
    conn: &Connection,
    id: &str,
    tools: &serde_json::Value,
    at: &str,
) -> rusqlite::Result<bool> {
    Ok(conn.execute(
        "UPDATE mcp_servers SET tools = ?2, tools_listed_at = ?3 WHERE id = ?1",
        params![id, to_json(tools)?, at],
    )? == 1)
}

/// The agent's servers, by server name.
pub fn bindings_of_agent(conn: &Connection, agent_id: &str) -> rusqlite::Result<Vec<Binding>> {
    conn.prepare_cached(
        "SELECT b.server_id, b.tool_allow FROM agent_mcp b JOIN mcp_servers s ON s.id = b.server_id
         WHERE b.agent_id = ?1 ORDER BY s.name",
    )?
    .query_map([agent_id], |r| {
        Ok(Binding {
            server_id: r.get(0)?,
            tool_allow: r
                .get::<_, Option<String>>(1)?
                .map(|t| from_json(1, &t))
                .transpose()?,
        })
    })?
    .collect()
}

/// Replaces every binding of the agent.
pub fn set_bindings(
    conn: &Connection,
    agent_id: &str,
    bindings: &[Binding],
) -> rusqlite::Result<()> {
    conn.execute("DELETE FROM agent_mcp WHERE agent_id = ?1", [agent_id])?;
    let mut ins = conn.prepare_cached(
        "INSERT INTO agent_mcp (agent_id, server_id, tool_allow) VALUES (?1, ?2, ?3)",
    )?;
    for b in bindings {
        ins.execute(params![
            agent_id,
            b.server_id,
            b.tool_allow.as_ref().map(to_json).transpose()?
        ])?;
    }
    Ok(())
}

/// Agents using the server, oldest agent first.
pub fn agents_of(conn: &Connection, server_id: &str) -> rusqlite::Result<Vec<String>> {
    conn.prepare_cached(
        "SELECT b.agent_id FROM agent_mcp b JOIN agents a ON a.id = b.agent_id
         WHERE b.server_id = ?1 ORDER BY a.created_at, a.id",
    )?
    .query_map([server_id], |r| r.get(0))?
    .collect()
}
