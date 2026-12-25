-- Mocks: a copy of the answered requests of a session, served again without the real server. A mock
-- has no reference to its session, so it stays when retention removes the session.

CREATE TABLE mocks (
  id          TEXT PRIMARY KEY,
  name        TEXT NOT NULL,
  -- The name in lowercase: names are unique without regard to case, also beyond ASCII.
  name_key    TEXT NOT NULL UNIQUE,
  created_at  INTEGER NOT NULL
);

CREATE TABLE mock_responses (
  mock_id      TEXT NOT NULL REFERENCES mocks (id) ON DELETE CASCADE,
  -- Order in which the responses were recorded.
  position     INTEGER NOT NULL,
  method       TEXT NOT NULL,
  -- The params without `_meta`, with sorted keys.
  params       TEXT NOT NULL,
  result       TEXT,
  error        TEXT,
  duration_ms  INTEGER NOT NULL,
  PRIMARY KEY (mock_id, position),
  CHECK ((result IS NULL) <> (error IS NULL))
);
CREATE INDEX mock_responses_request ON mock_responses (mock_id, method, params);
