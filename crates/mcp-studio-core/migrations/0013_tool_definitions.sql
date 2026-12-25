-- The tool definitions of a server that the user has seen last, one row per tool.
CREATE TABLE tool_definitions (
    server_id  TEXT NOT NULL REFERENCES servers (id) ON DELETE CASCADE,
    name       TEXT NOT NULL,
    definition TEXT NOT NULL,
    sha256     TEXT NOT NULL,
    PRIMARY KEY (server_id, name)
);

-- One row per server whose tools were read: what the last read found, and what the user still has to
-- see (a JSON object of tool name to definition, `null` for a removed tool).
CREATE TABLE tool_definition_reads (
    server_id TEXT PRIMARY KEY REFERENCES servers (id) ON DELETE CASCADE,
    latest    TEXT NOT NULL,
    pending   TEXT NOT NULL
);
