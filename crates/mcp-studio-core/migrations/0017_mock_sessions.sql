-- Sessions of the clients of a mock: the origin `mock` and a `mock_id` instead of a server, and the
-- mark of a message. SQLite cannot change a CHECK in place, so `sessions` is rebuilt.
--
-- As in 0015: this runs in one transaction with foreign keys on, so it is applied as a whole or not
-- at all. Dropping `sessions` while `messages` points at it would delete the messages through ON
-- DELETE CASCADE, so `messages` is copied too, and dropped first. Renaming `sessions_new` moves the
-- reference of `messages_new` along with it.

CREATE TABLE sessions_new (
  id               TEXT PRIMARY KEY,
  server_id        TEXT REFERENCES servers (id) ON DELETE CASCADE,
  mock_id          TEXT REFERENCES mocks (id) ON DELETE CASCADE,
  origin           TEXT NOT NULL CHECK (origin IN ('studio', 'proxy', 'imported', 'mock')),
  started_at       INTEGER NOT NULL,
  ended_at         INTEGER,
  protocol_version TEXT,
  server_info      TEXT,
  capabilities     TEXT,
  -- Name of the file and of the server it names; only for an imported session.
  imported_file    TEXT,
  imported_server  TEXT,
  CHECK ((origin IN ('studio', 'proxy')) = (server_id IS NOT NULL)),
  CHECK ((origin = 'mock') = (mock_id IS NOT NULL))
);
INSERT INTO sessions_new
  (rowid, id, server_id, origin, started_at, ended_at, protocol_version, server_info, capabilities,
   imported_file, imported_server)
SELECT rowid, id, server_id, origin, started_at, ended_at, protocol_version, server_info, capabilities,
  imported_file, imported_server
FROM sessions;

CREATE TABLE messages_new (
  id            INTEGER PRIMARY KEY AUTOINCREMENT,
  session_id    TEXT NOT NULL REFERENCES sessions_new (id) ON DELETE CASCADE,
  span_id       TEXT REFERENCES spans (id) ON DELETE SET NULL,
  direction     TEXT NOT NULL CHECK (direction IN ('out', 'in')),
  jsonrpc_id    TEXT,
  method        TEXT,
  payload       TEXT NOT NULL,
  bytes         INTEGER NOT NULL,
  tokens        INTEGER,
  token_source  TEXT CHECK (token_source IN ('estimate', 'exact')),
  ts            INTEGER NOT NULL,
  is_error      INTEGER NOT NULL DEFAULT 0,
  -- What the mock found for a request (`no_match`). No CHECK, so that a new mark needs no rebuild.
  mark          TEXT
);
INSERT INTO messages_new
  (id, session_id, span_id, direction, jsonrpc_id, method, payload, bytes, tokens, token_source, ts, is_error)
SELECT id, session_id, span_id, direction, jsonrpc_id, method, payload, bytes, tokens, token_source, ts, is_error
FROM messages;

-- The ids of deleted messages are not given out again.
DELETE FROM sqlite_sequence WHERE name = 'messages_new';
INSERT INTO sqlite_sequence (name, seq)
SELECT 'messages_new', seq FROM sqlite_sequence WHERE name = 'messages';

DROP TABLE messages;
DROP TABLE sessions;
ALTER TABLE sessions_new RENAME TO sessions;
ALTER TABLE messages_new RENAME TO messages;

CREATE INDEX sessions_server ON sessions (server_id, started_at);
CREATE INDEX sessions_mock ON sessions (mock_id);
CREATE INDEX messages_session ON messages (session_id, id);
CREATE INDEX messages_method ON messages (method);
CREATE INDEX messages_errors ON messages (session_id, is_error) WHERE is_error = 1;
