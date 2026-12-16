-- Reverts 0001_m1. Development and tests only: in production the rollback is
-- the backup taken before the migration (RNF 7.3).
DROP TABLE usage_events;
DROP TABLE tasks;
DROP TABLE messages;
DROP TABLE threads;
DROP TABLE agents;
DROP TABLE projects;
DROP TABLE catalog_state;
DROP TABLE providers;
DROP TABLE secrets;
DROP TABLE settings;
DROP TABLE instance_meta;
