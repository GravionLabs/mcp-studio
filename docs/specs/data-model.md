# Data Model

All state lives in one SQLite database in the app data directory, accessed via `sqlx` with
versioned migrations. Secrets are stored only as keyring references.

## Tables

| Table                   | Key fields                                                                                                                                                                                                                                                                  |
| ----------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `servers`               | id, name, transport (`stdio` \| `http`), command, args (JSON), env (JSON, secrets as `keyring:` references), cwd, url, headers (JSON), tags, roots (JSON, folders offered to the server), protocol_version (`NULL` = automatic), created_at, updated_at                     |
| `tool_definitions`      | server_id, name, definition (JSON with sorted keys, secrets masked), sha256 — per tool what the user has seen last                                                                                                                                                          |
| `tool_definition_reads` | server_id, latest (JSON, what the last read found), pending (JSON, tool name to definition or `null`, not seen yet)                                                                                                                                                         |
| `environments`          | id, name, variables (JSON) — for `{{var}}` placeholders in args, headers, and tool arguments                                                                                                                                                                                |
| `collections`           | id, parent_id, name, sort_order — a folder tree                                                                                                                                                                                                                             |
| `requests`              | id, collection_id, server_id, method, tool_name, arguments (JSON), notes                                                                                                                                                                                                    |
| `history`               | id, server_id, method, target, arguments (JSON, as entered), is_error, cancelled, duration_ms, result (JSON, secrets masked; large results replaced by a marker), error, ts                                                                                                 |
| `sessions`              | id, server_id, mock_id, origin (`studio` \| `proxy` \| `imported` \| `mock`), started_at, ended_at, protocol_version, server_info (JSON), capabilities (JSON), imported_file, imported_server — `studio` and `proxy` have a server_id, `mock` a mock_id, `imported` neither |
| `messages`              | id, session_id, span_id, direction (`out` \| `in`), jsonrpc_id, method, payload (JSON), bytes, is_error, tokens, token_source (`estimate` \| `exact`), ts, mark (`no_match`, `no_match_fallback`, or `NULL`)                                                                |
| `spans`                 | id, trace_id, parent_id, kind (`session` \| `flow` \| `step` \| `llm` \| `tool`), name, started_at, ended_at, status, attributes (JSON)                                                                                                                                     |
| `flows`                 | id, name, graph (JSON), version, updated_at                                                                                                                                                                                                                                 |
| `mocks`                 | id, name, name_key (the name in lowercase, unique), created_at, unmatched (`error` \| `first_response`), latency — see Mocks below                                                                                                                                          |
| `mock_responses`        | mock_id, position, method, params (without `_meta`, keys sorted), result or error (JSON), duration_ms                                                                                                                                                                       |
| `prices`                | model, input_per_mtok, output_per_mtok, cache_read_per_mtok, cache_write_per_mtok, currency                                                                                                                                                                                 |

## Rules

- `messages.payload` stores the raw message as received, so the inspector can show exactly what was
  on the wire.
- Placeholders (`{{var}}`) are resolved at call time; the resolved value is recorded in `messages`,
  but secrets are masked before storage.
- A secret in `servers.env` or `servers.headers` is written as `keyring:<service>/<key>` and resolved
  only in Rust when the process or request starts.
- History retention is configurable on the Settings page (default: 30 days or 100,000 messages, whichever comes first). The limits are stored in the `settings` table under `retention` and applied at startup and when saved.
- The address of another MCP Registry is stored in the `settings` table under `mcp_registry.address`; empty or absent means the official one. It holds no user name or password.

## Mocks

A mock (`mock.rs`) is a copy of the answered requests of one session: each request the client sent
(`out`) with the response of the server (`in`) that has its id, in the order of the responses. It
does not refer to the session, so retention and removing a session leave it alone. It is stored in
one transaction and is not part of the workspace export. A request matches a row with the same method
and `params`; the first by position is the answer. The payloads are those of `messages`, so secrets
are masked in them. A mock can also come from a file (see [Export and import](#export-and-import)).

Two columns of `mocks` hold its options, which are read for every request. `unmatched` says what a
request without a match gets: `error`, or `first_response`, the first row by position of the same
tool, resource or prompt (`tools/call`, `resources/read`, `prompts/get`), and the error without one.
With `latency` an answer waits for the `duration_ms` of its row, at most 60 seconds. The defaults
(`error`, 0) are what a mock did before it had options.

The user can edit and delete single rows (`mock/entries.rs`), named by `mock_id` and `position`. An edit
replaces `params`, `result` and `error` in one statement; `params` are stored in the same form as
recorded ones, and `method` and `duration_ms` stay. Deleting a row leaves a gap in `position`. A mock
can lose all its rows; it then answers only `ping`, and its exported file is refused at import.

The sessions of the clients of a mock have the origin `mock` and refer to it, so they and their
messages go with it; the spans stay until retention removes them, as for a server. `messages.mark` is
set on a request of such a client that found no recorded response (`no_match`, or `no_match_fallback`
when the fallback answered it); it is text without a `CHECK`, so that another mark needs no rebuild
of the table. Such a session is not exported.

## Export and import

- Collections export as JSON files and flows as YAML files, so teams can share them in Git.
- Server definitions export without secrets; keyring references are kept as placeholders.
- The whole workspace (servers, environments, collections, saved requests, flows, test suites,
  prices) exports to one JSON file (`workspace.rs`). The file holds the stored rows, so it names
  secrets (`keyring:<name>`) but never their values; history, sessions and settings stay local.
  Import shows what would be added or replaced, applies it in one transaction, never deletes, and
  lists the secrets that are missing from the keyring. Environments match by name, everything else
  by id.
- One recorded session exports to a JSON file (`session_file.rs`): `format: "mcp-studio-session"`,
  `version: 1`, `exportedAt`, `server` (`name`, `info`), `protocolVersion`, `clientInfo`, `origin`,
  `startedAt`, `endedAt`, `open`, and `messages` (`direction`, `ts`, `bytes`, `tokens`,
  `tokenSource`, `message`). It holds nothing of the server definition. Masked are the values of the
  secrets the server uses (keyring references of the server and of the environments, the OAuth
  sign-in, values written under a secret name), `Authorization`, `Cookie` and API key headers,
  bearer tokens, and values under keys named like a secret, also in JSON inside a string and as
  `"<name>": <value>` in running text. Headers count as fields, as `Name: value` lines, as
  `{"name", "value"}` (or `values`) pairs, and in lists of any length as the item after a header
  name. In running text, pairs and lists are only found in a complete JSON object or list that is not
  escaped there. A secret that cannot be read stops the export; a keyring reference with
  `{{variables}}` in its name is resolved with every environment, and stops it when none of them
  gives a stored secret. The file is written to a temporary file and then renamed.
- The user can add own masking to that export: regular expressions of the crate `regex` (compiled
  size limited to 1 MiB) and JSON pointers with `*` for every key or index of one level. Both apply
  to the arguments of a request and the result of a response; a pattern also to numbers and keys
  there and to the server name and info and the client info of the file, a path also to the server
  info as `/serverInfo/…`. They are applied after the masking of secrets, which cannot be switched
  off. A rule that cannot be used stops the export. The rules of the last export are stored in the
  `settings` table under `session_export_masking`, never in the file.
- Such a file imports as a new session with the origin `imported` and an id of its own, without a
  server; ids in the file are not used. The messages keep their direction, time, size, token count
  and payload, and the session keeps the names of the file and of the server. A file with another
  `format`, another `version`, invalid JSON, a missing field, a time out of range or more than 200 MB
  is refused with the reason. The session is stored in one transaction. Retention applies to its
  messages as to all others, by their own times, so messages older than the age limit go at the next
  cleanup. Imported sessions are listed under **Sessions…** and removed there one by one.
- One mock exports to a JSON file (`mock_file.rs`): `format: "mcp-studio-mock"`, `version: 1`, `name`,
  `options` (`unmatched`: `error` or `firstResponse`, `latency`) and `responses` in their order
  (`method`, `params`, either `result` or `error`, `durationMs`). It is pretty printed and holds no
  time of the export and no id, so an unchanged mock gives the same bytes. It is masked like an
  exported session, but without a server there are no known secrets to look for; the stored payloads
  had them masked when they were recorded. The user cannot add own masking.
- Such a file imports as a new mock in one transaction. When the name is taken (without regard to
  case), the new mock gets the first free `<name> 2`, `<name> 3` and so on. A file with another
  `format`, another `version`, invalid JSON, a missing field, no response, a negative duration, a
  name a mock cannot have or more than 200 MB is refused with the reason.

## Baseline files

A baseline (`crates/mcp-studio-core/src/baseline.rs`) is a JSON file that a user commits, not part
of the database: `format: "mcp-studio-baseline"`, `version: 1`, `server` (name and version),
`protocolVersion`, `tools`, `resources`, `resourceTemplates` and `prompts`. It is pretty printed and
sorted by name, with the keys of schemas sorted, and holds no time and no path, so an unchanged
server gives the same bytes. Another `format` or `version` is refused.

A baseline can also hold `calls`, taken from the saved `tools/call` requests of the server: `name`,
`tool`, `arguments` as saved (`{{variables}}` stay unresolved), `exact`, `ignore`, `failed` and
`response`, and `ignore` for all calls. Both fields are left out when empty, so a file without calls
is as before; the version stays 1. Responses are masked like an exported session, and a request
whose arguments hold a secret is refused. A response can hold times or ids, so a file with calls
can differ from one save to the next.

Comparing two baselines lists what was added, removed and changed, each as breaking, compatible or
unknown, and the token estimate per tool before and after. For an input schema, accepting fewer
values breaks clients; for an output schema, accepting more does. A removed property always breaks.
Schema keywords the rules do not understand (`$ref`, `$defs`, `oneOf`, `anyOf`, `pattern`, …) are
unknown when they change.

Comparing calls runs them again, one after the other, each with a limit of 60 seconds, with the
active environment. By default the structure of the responses is compared: added, missing and
differently typed fields. The elements of a list count as one (`*`), so their number and order do
not matter, and an empty list says nothing about its elements. A field is missing when no element
has it any more, or when every element had it and one lacks it now. With `exact`, values and list
positions count too. `ignore` holds JSON pointers into the response, where `*` stands for one level,
and covers what is below them. A missing field, another type, another value (`exact`) and a call
that fails now and did not before are breaking; an added field is compatible.

The **Baseline** tab of a connected server saves such a file and compares the server with one; it
does not remember the path. Before a call runs, for saving or comparing, the user confirms the list;
a tool without `readOnlyHint: true` is marked and not selected at first.

`mcp-studio-cli compare <baseline file>` does the same without the app, for CI, and `--write` renews
the file. It runs the calls only with `--allow-tools`, without an environment, so a call with a
`{{variable}}` cannot run there; see the README ("Compare a server with a baseline in CI").

## Migrations

| Migration                       | Adds                                           |
| ------------------------------- | ---------------------------------------------- |
| `0001_init`                     | All tables of the first version                |
| `0002_message_flags`            | `messages.is_error` for cheap error filtering  |
| `0003_history`                  | The `history` table                            |
| `0004_server_oauth`             | `servers.oauth`                                |
| `0009_server_azure_credentials` | `servers.azure_credentials`                    |
| `0010_client_routes`            | `client_routes`                                |
| `0011_server_roots`             | `servers.roots`                                |
| `0012_server_protocol_version`  | `servers.protocol_version`                     |
| `0013_tool_definitions`         | `tool_definitions`, `tool_definition_reads`    |
| `0014_flow_call_output_schema`  | `flow_run_calls.output_schema`                 |
| `0015_imported_sessions`        | Sessions without a server (origin `imported`)  |
| `0016_mocks`                    | `mocks`, `mock_responses`                      |
| `0017_mock_sessions`            | Sessions of mocks (`mock_id`), `messages.mark` |
| `0018_mock_options`             | `mocks.unmatched`, `mocks.latency`             |

## Routing clients

`client_routes` remembers entries of other clients' configuration files (Claude Desktop, Claude
Code, VS Code's `mcp.json`, the Copilot CLI's `mcp-config.json`, OpenCode's `opencode.json`) that MCP
Studio pointed at its proxy (`client_routes.rs`; the file layouts are in `client_formats.rs`). Routing registers the server in MCP
Studio (secrets move into the keyring), copies the file to `<app data>/client-backups/` (readable
by the user only), and replaces just that entry. The row holds the entry that was written; the
original is read back from the backup when the route is undone, and is not restored over an entry
that was edited since unless forced. Files are written atomically and not when another program
changed them in between. Keys of an entry that are the client's own (a tool list, an `enabled` flag)
stay; entries that use `${...}` variables or an `envFile` are not routed, because MCP Studio does
not expand them; a file that is not plain JSON (VS Code allows comments) is reported, not changed.

## Requests from servers

Sampling and elicitation requests are not stored beyond the recorded messages: they wait in memory
(`client_requests.rs`) until the user answers in the dialog, the server withdraws them, or the
session ends. Request and answer are recorded like every other JSON-RPC message. A model draft for a
sampling request is only made when the user asks for it, and only text is sent to the provider.

## Keyring entries

Secrets are stored under the service `dev.gravionlabs.mcp-studio`:

- `keyring:<name>` references in `servers.env`, `servers.headers`, and `environments.variables`;
- `oauth/<server id>`: the OAuth credentials (JSON) of one server;
- names beginning with `imported/` come from the client import.
