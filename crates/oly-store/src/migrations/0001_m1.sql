-- M1 schema: SRS §5 subset with the m1-plano decisions D7–D9 and D12.
-- Immutable once released: changes go in a new migration.

CREATE TABLE instance_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);  -- instance_id, mode
-- Random 128-bit id; it goes in the AAD of every secret, so it never changes.
INSERT INTO instance_meta (key, value) VALUES ('instance_id', 'ins_' || lower(hex(randomblob(16))));

CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL CHECK(json_valid(value)), updated_at TEXT NOT NULL);

CREATE TABLE secrets (
  id TEXT PRIMARY KEY,                 -- sec_...
  kind TEXT NOT NULL,                  -- api_key | bot_token | ...
  label TEXT NOT NULL,
  nonce BLOB NOT NULL, ciphertext BLOB NOT NULL, key_version INTEGER NOT NULL,
  fingerprint TEXT NOT NULL,           -- last 4 characters for display, never the value
  dedup_mac TEXT,                      -- D12: HMAC of key + origin under a master subkey
  created_at TEXT NOT NULL, rotated_at TEXT
);
-- D12: the same key on the same origin is refused by the database too.
CREATE UNIQUE INDEX secrets_dedup_mac ON secrets(dedup_mac) WHERE dedup_mac IS NOT NULL;

CREATE TABLE providers (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('api','local','cli','oauth')),
  vendor TEXT NOT NULL,
  billing TEXT NOT NULL CHECK(billing IN ('metered','subscription','local')),
  label TEXT NOT NULL, base_url TEXT, secret_id TEXT REFERENCES secrets(id),
  status TEXT NOT NULL,                -- connected | detected | error | key_lost | blocked
  status_detail TEXT, config TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(config)),
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);
CREATE UNIQUE INDEX one_subscription_per_vendor ON providers(vendor) WHERE billing = 'subscription';

CREATE TABLE catalog_state (
  section TEXT PRIMARY KEY,
  version TEXT NOT NULL, published_at TEXT NOT NULL, source TEXT NOT NULL, applied_at TEXT NOT NULL,
  body TEXT NOT NULL CHECK(json_valid(body))
);

CREATE TABLE projects (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, description TEXT, root_path TEXT NOT NULL,
  created_at TEXT NOT NULL, archived_at TEXT
);

CREATE TABLE agents (
  id TEXT PRIMARY KEY, name TEXT NOT NULL, role TEXT, description TEXT,
  icon TEXT,
  workdir TEXT NOT NULL,
  provider_id TEXT REFERENCES providers(id), model_id TEXT, reasoning TEXT,
  approval_policy TEXT NOT NULL DEFAULT '{}' CHECK(json_valid(approval_policy)),
  server_subscription_ack TEXT,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL
);

CREATE TABLE threads (
  id TEXT PRIMARY KEY, agent_id TEXT REFERENCES agents(id), project_id TEXT REFERENCES projects(id),
  channel TEXT NOT NULL CHECK(channel IN ('app','web','telegram','routine','team')),
  external_ref TEXT,
  cli_session_ref TEXT,
  title TEXT CHECK(title IS NULL OR length(title) BETWEEN 1 AND 100),  -- D7: thread.rename
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL             -- time of the last message: thread.list order
);
CREATE INDEX threads_by_updated ON threads(updated_at DESC, id DESC);

CREATE TABLE messages (
  id TEXT PRIMARY KEY, thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK(role IN ('user','agent','system','tool')),
  principal TEXT NOT NULL,
  provenance TEXT NOT NULL,
  body TEXT NOT NULL CHECK(json_valid(body)), created_at TEXT NOT NULL
);
-- chat.history pages by rowid inside a thread (the index carries the rowid).
CREATE INDEX messages_by_thread ON messages(thread_id);

CREATE TABLE tasks (
  id TEXT PRIMARY KEY, project_id TEXT REFERENCES projects(id),
  root_id TEXT NOT NULL, parent_id TEXT REFERENCES tasks(id), depth INTEGER NOT NULL,
  agent_id TEXT NOT NULL REFERENCES agents(id), thread_id TEXT REFERENCES threads(id),
  principal TEXT NOT NULL,
  "trigger" TEXT NOT NULL,
  title TEXT NOT NULL, input TEXT NOT NULL CHECK(json_valid(input)),
  status TEXT NOT NULL CHECK(status IN ('queued','waiting_slot','running','waiting_approval','waiting_quota','paused','interrupted','done','failed','cancelled')),
  result TEXT, error_code TEXT, error_detail TEXT,
  attempt INTEGER NOT NULL DEFAULT 0, lease_owner TEXT, lease_until TEXT,
  idempotency_key TEXT UNIQUE,
  budget_musd INTEGER, spent_musd INTEGER NOT NULL DEFAULT 0,
  created_at TEXT NOT NULL, started_at TEXT, finished_at TEXT
);
CREATE INDEX tasks_ready ON tasks(status, created_at) WHERE status IN ('queued','waiting_slot');
-- thread.list "busy" and thread.delete look tasks up by thread.
CREATE INDEX tasks_by_thread ON tasks(thread_id, status);

-- No foreign keys on purpose: usage outlives threads, tasks and providers (CUS-01).
CREATE TABLE usage_events (
  id TEXT PRIMARY KEY, at TEXT NOT NULL, instance_id TEXT NOT NULL,
  provider_id TEXT NOT NULL, vendor TEXT NOT NULL, model_id TEXT NOT NULL, billing TEXT NOT NULL,
  agent_id TEXT, project_id TEXT, task_id TEXT, workflow_id TEXT, run_id TEXT,
  input_tokens INTEGER NOT NULL, output_tokens INTEGER NOT NULL,
  cache_read_tokens INTEGER NOT NULL DEFAULT 0, cache_write_tokens INTEGER NOT NULL DEFAULT 0, reasoning_tokens INTEGER NOT NULL DEFAULT 0,
  duration_ms INTEGER NOT NULL,
  est_cost_musd INTEGER,
  price_version TEXT,
  reported_cost_musd INTEGER,
  quota_pct REAL,
  synced_at TEXT
);
-- D8: usage.summary filters a UTC range built from local days.
CREATE INDEX usage_by_at ON usage_events(at);
