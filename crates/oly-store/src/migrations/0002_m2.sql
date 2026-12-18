-- M2 schema: SRS §5 (grants, memories, approvals, mcp_servers, agent_mcp,
-- audit_log) with the decisions of docs/arquitetura/m2-plano.md §8 and the
-- requirements of docs/seguranca/ameacas-m2.md. Immutable once released.

-- Agents become real (EST-01, EST-02). `workdir` is now `agents/<id>/work/`;
-- AGENTS.md sits one level up, outside the agent's writable area (D-9). The
-- core moves the M1 default agent on its first start (plan §3.1).
ALTER TABLE agents ADD COLUMN archived_at TEXT;
ALTER TABLE agents ADD COLUMN memory_budget_tokens INTEGER NOT NULL DEFAULT 1500
  CHECK(memory_budget_tokens BETWEEN 200 AND 8000);
-- Last AGENTS.md confirmed in the app: what the agent uses (A-04). At most 64 KiB.
ALTER TABLE agents ADD COLUMN instructions TEXT CHECK(instructions IS NULL OR length(CAST(instructions AS BLOB)) <= 65536);
ALTER TABLE agents ADD COLUMN instructions_sha256 TEXT;
-- "Pode rodar comandos no terminal" (design 5.7.2). Off for a new agent (SRS §11.3).
ALTER TABLE agents ADD COLUMN exec_enabled INTEGER NOT NULL DEFAULT 0 CHECK(exec_enabled IN (0, 1));

-- What the system prompt of the thread holds, to send only changes after the
-- first turn (SRS §10.1, plan §3.3): {"v":1,"instructions_sha256","core":[[id,updated_at]...],"summary_message_id"}.
ALTER TABLE threads ADD COLUMN context TEXT CHECK(context IS NULL OR json_valid(context));

-- EST-04. One row per folder, command prefix or network permission.
CREATE TABLE grants (
  id TEXT PRIMARY KEY,                 -- grt_...
  agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
  scope TEXT NOT NULL CHECK(scope IN ('path','command','network','mcp','library')),
  target TEXT NOT NULL,                -- canonical folder | argv prefix | '*'
  can_read INTEGER NOT NULL CHECK(can_read IN (0, 1)),
  can_write INTEGER NOT NULL CHECK(can_write IN (0, 1)),
  can_exec INTEGER NOT NULL CHECK(can_exec IN (0, 1)),
  require_approval INTEGER NOT NULL DEFAULT 0 CHECK(require_approval IN (0, 1)),
  origin TEXT NOT NULL CHECK(origin IN ('default','project','user')),
  created_at TEXT NOT NULL,
  UNIQUE(agent_id, scope, target)
);

-- "Sempre" on an approval card (A-12): no question for `action` within `scope`.
CREATE TABLE approval_rules (
  id TEXT PRIMARY KEY,                 -- rul_...
  agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
  action TEXT NOT NULL,
  scope TEXT NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE(agent_id, action, scope)
);

-- EST-03. `seq` is the rowid alias the FTS index points at: an implicit rowid
-- could be renumbered by VACUUM and detach the index (plan D-M2-9).
CREATE TABLE memories (
  seq INTEGER PRIMARY KEY,
  id TEXT NOT NULL UNIQUE,             -- mem_...
  agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
  body TEXT NOT NULL CHECK(length(body) BETWEEN 1 AND 1000),
  tier TEXT NOT NULL CHECK(tier IN ('core','recall')),
  author TEXT NOT NULL CHECK(author IN ('agent','user')),
  user_locked INTEGER NOT NULL DEFAULT 0 CHECK(user_locked IN (0, 1)),
  -- Saved in a tainted turn (A-02): stays recall until the user promotes it.
  tainted INTEGER NOT NULL DEFAULT 0 CHECK(tainted IN (0, 1)),
  source_task_id TEXT,                 -- no FK: the memory outlives its thread
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
  CHECK(NOT (tainted = 1 AND tier = 'core' AND user_locked = 0))  -- only the user promotes it
);
CREATE INDEX memories_by_agent ON memories(agent_id, tier, updated_at DESC);

CREATE VIRTUAL TABLE memories_fts USING fts5(
  body, content='memories', content_rowid='seq', tokenize='unicode61 remove_diacritics 2'
);
-- PRAGMA secure_delete does not reach FTS5 index pages: deleted memories must
-- not survive in the index (A-20). Persistent option of the index.
INSERT INTO memories_fts(memories_fts, rank) VALUES ('secure-delete', 1);
-- External content: the index follows the table, deletes included (A-20).
CREATE TRIGGER memories_ai AFTER INSERT ON memories BEGIN
  INSERT INTO memories_fts(rowid, body) VALUES (new.seq, new.body);
END;
CREATE TRIGGER memories_ad AFTER DELETE ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, body) VALUES ('delete', old.seq, old.body);
END;
CREATE TRIGGER memories_au AFTER UPDATE OF body ON memories BEGIN
  INSERT INTO memories_fts(memories_fts, rowid, body) VALUES ('delete', old.seq, old.body);
  INSERT INTO memories_fts(rowid, body) VALUES (new.seq, new.body);
END;

-- Approvals (EST-04, A-11, A-12).
CREATE TABLE approvals (
  id TEXT PRIMARY KEY,                 -- apr_...
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  agent_id TEXT NOT NULL,
  thread_id TEXT,
  action TEXT NOT NULL,
  -- JSON array: SHA-256 of each normalised action of the grouped card (tool +
  -- canonical arguments + task + call id). The approval runs exactly those, once (A-11).
  action_hashes TEXT NOT NULL CHECK(json_valid(action_hashes) AND json_array_length(action_hashes) >= 1),
  detail TEXT NOT NULL CHECK(json_valid(detail)),   -- the Approval fields shown, redacted
  status TEXT NOT NULL CHECK(status IN ('pending','approved','denied','expired','cancelled')),
  requested_at TEXT NOT NULL, expires_at TEXT NOT NULL,
  decided_via TEXT CHECK(decided_via IN ('desktop','web','telegram')),
  decided_at TEXT
);
CREATE INDEX approvals_pending ON approvals(status, requested_at) WHERE status = 'pending';
CREATE INDEX approvals_by_task ON approvals(task_id);
CREATE INDEX approvals_by_thread ON approvals(thread_id, requested_at);

-- MCP (EST-05). Secret ids are JSON maps name -> sec_...; the secrets carry the
-- command or URL in their AAD (A-14).
CREATE TABLE mcp_servers (
  id TEXT PRIMARY KEY,                 -- mcp_...
  name TEXT NOT NULL UNIQUE CHECK(length(name) BETWEEN 1 AND 40),
  transport TEXT NOT NULL CHECK(transport IN ('stdio','http')),
  command TEXT, args TEXT NOT NULL DEFAULT '[]' CHECK(json_valid(args)), url TEXT,
  env_secret_ids TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(env_secret_ids)),
  header_secret_ids TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(header_secret_ids)),
  start_mode TEXT NOT NULL DEFAULT 'on_demand' CHECK(start_mode IN ('on_demand','always')),
  uses_network INTEGER NOT NULL DEFAULT 0 CHECK(uses_network IN (0, 1)),
  -- Last tools/list: [{name, description, input_schema, writes, destructive, sha256}].
  tools TEXT CHECK(tools IS NULL OR json_valid(tools)),
  tools_listed_at TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
  CHECK((transport = 'stdio' AND command IS NOT NULL AND url IS NULL)
     OR (transport = 'http' AND url IS NOT NULL AND command IS NULL))
);
-- tool_allow: NULL = every tool, pinned on first listing; else
-- {"<tool>": {"sha256": "...", "allowed": true, "read_only": false}}; sha256 is
-- the definition the user saw when allowing it (A-16).
CREATE TABLE agent_mcp (
  agent_id TEXT NOT NULL REFERENCES agents(id) ON DELETE CASCADE,
  server_id TEXT NOT NULL REFERENCES mcp_servers(id) ON DELETE CASCADE,
  tool_allow TEXT CHECK(tool_allow IS NULL OR json_valid(tool_allow)),
  PRIMARY KEY(agent_id, server_id)
);

-- Audit (RNF-SEG-05, A-21). `hash` = HMAC-SHA-256 under a key derived from the
-- master key (HKDF, info "oly/audit/v1") over prev_hash and the row's fields;
-- written in the same transaction as the action it records. No FKs: the log
-- outlives agents, threads and tasks.
CREATE TABLE audit_log (
  -- No AUTOINCREMENT: its sqlite_sequence table would outlive the down migration;
  -- retention prunes the oldest rows only, so a seq is never reused.
  seq INTEGER PRIMARY KEY, at TEXT NOT NULL,
  actor TEXT NOT NULL,                 -- agent:<id> | owner | app
  agent_id TEXT,
  action TEXT NOT NULL,                -- fs.read | exec | mcp.call | grants.widen | ...
  kind TEXT NOT NULL CHECK(kind IN ('file','command','mcp','memory','permissions','agent','approval','checkpoint')),
  resource TEXT NOT NULL,
  decision TEXT NOT NULL CHECK(decision IN ('allow','deny','approved','denied_by_user','error')),
  reason TEXT, task_id TEXT, thread_id TEXT,
  detail TEXT CHECK(detail IS NULL OR json_valid(detail)),   -- redacted; sizes and hashes, never content
  prev_hash TEXT NOT NULL, hash TEXT NOT NULL
);
CREATE INDEX audit_by_at ON audit_log(at);
CREATE INDEX audit_by_agent ON audit_log(agent_id, seq DESC);
