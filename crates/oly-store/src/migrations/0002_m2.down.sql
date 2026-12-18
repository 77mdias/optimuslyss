-- Reverts 0002_m2. Development and tests only: in production the rollback is
-- the backup taken before the migration (RNF 7.3).
DROP TABLE audit_log;
DROP TABLE agent_mcp;
DROP TABLE mcp_servers;
DROP TABLE approvals;
DROP TABLE memories_fts;
DROP TABLE memories;
DROP TABLE approval_rules;
DROP TABLE grants;
ALTER TABLE threads DROP COLUMN context;
ALTER TABLE agents DROP COLUMN exec_enabled;
ALTER TABLE agents DROP COLUMN instructions_sha256;
ALTER TABLE agents DROP COLUMN instructions;
ALTER TABLE agents DROP COLUMN memory_budget_tokens;
ALTER TABLE agents DROP COLUMN archived_at;
