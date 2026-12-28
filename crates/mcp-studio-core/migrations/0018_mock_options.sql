-- The options of a mock. The defaults are what a mock did before it had options: an error for an
-- unmatched request, and every answer at once.

-- What an unmatched request gets: `error` or `first_response`. No CHECK, so that a new choice needs
-- no rebuild.
ALTER TABLE mocks ADD COLUMN unmatched TEXT NOT NULL DEFAULT 'error';
-- 1: an answer takes as long as recorded.
ALTER TABLE mocks ADD COLUMN latency INTEGER NOT NULL DEFAULT 0;
