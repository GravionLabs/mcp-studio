# Architecture

Three layers: Angular renders, Rust connects and measures, SQLite and the OS keyring store. The core
crate (`mcp-studio-core`) does not know about Tauri, so it can later be reused as a CLI for CI tests.

```mermaid
flowchart LR
  subgraph Webview["Angular 22 (webview)"]
    UI["Servers · Explorer · Playground<br/>Inspector · Traces · Flows"]
    IPC["TauriIpcService"]
    UI --- IPC
  end
  subgraph Rust["Rust core (Tauri 2)"]
    T["src-tauri<br/>commands, events, plugins"]
    C["mcp-studio-core<br/>SessionManager (rmcp), RecordingTransport,<br/>trace recorder, token counter, flow engine"]
    L["mcp-studio-llm<br/>Anthropic, OpenAI-compatible, Ollama"]
    S[("SQLite + OS keyring")]
    T --> C
    C --> L
    C --> S
  end
  IPC -- invoke --> T
  T -- events --> IPC
  C <-- "HTTPS, Browse registry" --> R["MCP Registry"]
  C <-- JSON-RPC --> SS["MCP server (stdio)"]
  C <-- JSON-RPC --> SH["MCP server (Streamable HTTP)"]
  L <-- HTTPS --> API["LLM APIs"]
  Client["Real client<br/>(Claude Code, Claude Desktop)"] -- "proxy (M1)" --> C
```

Every message between the core and an MCP server passes through the `RecordingTransport`; the
inspector, tracing, and token metering all read from what it records.

## Rust backend

All MCP connections, secrets, and measurements live in Rust; the frontend talks to it only through
Tauri commands and events. stdio processes therefore run outside the browser sandbox, and the
webview never sees an API key.

### Cargo workspace

| Crate                    | Responsibility                                                                                                         |
| ------------------------ | ---------------------------------------------------------------------------------------------------------------------- |
| `crates/mcp-studio-core` | Domain without Tauri: server registry, session manager, recorder, token counter, flow engine. Tested with `cargo test` |
| `crates/mcp-studio-llm`  | LLM provider abstraction (Anthropic, OpenAI-compatible and Ollama) for flows and AI features                           |
| `src-tauri`              | Thin layer: commands, events, plugins, app state                                                                       |

### Building blocks

- **MCP client**: the official Rust SDK `rmcp` with the `child-process` (stdio) and Streamable HTTP
  transports. A `SessionManager` holds one `RunningService` per server and manages reconnects and
  lifecycle.
- **Output check**: `SessionManager::call_tool` checks the result of a tool that declares an
  `outputSchema` (`output_check.rs`, crate `jsonschema`). The schema comes from the tool list the
  session last read; a `$ref` outside the schema is never fetched. The inspector checks recorded
  responses with `message_store::check_response`, against the `tools/list` recorded last before the
  call in the same session, only for the messages it shows; nothing is stored.
- **Interception**: every transport is wrapped in a `RecordingTransport` that records each raw
  JSON-RPC message (direction, timestamp, bytes) before `rmcp` parses it. See
  [recording-and-observability.md](recording-and-observability.md).
- **Proxy mode**: `mcp-studio-proxy` (stdio, see below) and a local HTTP endpoint
  (`http://127.0.0.1:38465/mcp/<server>`, `http_proxy.rs`) forward to real servers. Claude Desktop or
  Claude Code point at them, and every call shows up in the inspector.
- **Persistence**: SQLite via `sqlx` (servers, collections, history, traces, flows). Secrets in the
  OS keyring (`keyring` crate), never in the database. See [data-model.md](data-model.md). For runs
  without a keyring, `secrets::EnvStore` reads them from `MCP_STUDIO_SECRET_<NAME>` variables,
  read-only (`secrets::variable_names`).
- **Async**: `tokio`; long-running calls are cancellable (`notifications/cancelled`) and report
  progress as Tauri events.
- **Plugins**: `tauri-plugin-store` (UI settings), `tauri-plugin-single-instance`,
  `tauri-plugin-dialog` (import/export), `tauri-plugin-opener` (OAuth redirect in the browser).
- **Environment**: stdio servers are spawned with the login-shell `PATH` resolved at startup, so
  `npx` and `uvx` work from the GUI app; overridable per server.

### IPC contract

Types that cross the boundary derive `specta::Type` in `mcp-studio-core`; `specta-typescript` generates
`src/app/core/bindings.ts`, and a test fails when the checked-in file is stale (`pnpm bindings`
regenerates it). This replaces `tauri-specta`, which lags behind the current `specta` release; commands
are wrapped by hand in `TauriIpcService`, one method per command.

| Kind    | Name                                                                                        | Purpose                                     |
| ------- | ------------------------------------------------------------------------------------------- | ------------------------------------------- |
| Command | `server_list`, `server_get`, `server_add`, `server_update`, `server_remove`                 | Registry CRUD                               |
| Command | `import_sources`, `import_preview`, `import_apply`                                          | Import from Claude Desktop / Claude Code    |
| Command | `environment_list`, `environment_add`, `environment_update`, `environment_remove`           | Environments and variables                  |
| Command | `mcp_registry_list`, `mcp_registry_open_link`                                               | Browse the MCP Registry                     |
| Command | `mcp_registry_address`, `mcp_registry_set_address`                                          | The registry that is asked                  |
| Command | `secret_set`, `secret_delete`                                                               | Keyring access (values never come back)     |
| Command | `server_connect`, `server_disconnect`, `server_logs`                                        | Session lifecycle and log buffer            |
| Command | `oauth_sign_in`, `oauth_sign_out`, `oauth_status`                                           | OAuth 2.1 for Streamable HTTP servers       |
| Command | `server_details`, `tools_list`, `resources_list`, `resource_templates_list`, `prompts_list` | Explorer                                    |
| Command | `tool_definition_changes`, `tool_definitions_seen`                                          | Changed tool definitions                    |
| Command | `tool_call`, `request_cancel`, `resource_read`, `prompt_get`                                | Playground                                  |
| Command | `collections_tree`, `collection_*`, `request_save/update/delete`                            | Collections and saved requests              |
| Command | `collection_export`, `collection_import`                                                    | Portable collection files                   |
| Command | `history_list`, `history_clear`                                                             | Request history                             |
| Command | `messages_query`, `message_output_check`                                                    | Inspector                                   |
| Command | `session_list`, `session_export_preview`, `session_export`, `session_export_rules`          | Export of a recorded session                |
| Command | `mock_list`, `mock_create`, `mock_set_options`, `mock_remove`                               | Mocks of recorded sessions                  |
| Command | `mock_entries`, `mock_entry_read`, `mock_entry_save`, `mock_entry_remove`                   | Recorded entries of a mock                  |
| Command | `mock_export`, `mock_import`                                                                | Portable mock files                         |
| Command | `proxy_info`, `proxy_set_environment`                                                       | Proxy mode                                  |
| Event   | `mcp://status`                                                                              | Connection state per server                 |
| Event   | `mcp://message`                                                                             | Each recorded JSON-RPC message              |
| Event   | `mcp://log`                                                                                 | stderr lines and MCP log notifications      |
| Event   | `mcp://list-changed`                                                                        | Tools/resources/prompts changed on a server |
| Event   | `mcp://tool-definitions`                                                                    | Unseen tool definition changes differ now   |
| Event   | `mcp://progress`                                                                            | Progress notifications of running calls     |
| Event   | `flow://step`                                                                               | Flow run progress (M3)                      |

### Other building blocks

- **Sessions** (`session.rs`): one `rmcp` client per server; the transport is wrapped in the
  `RecordingTransport`; stdio servers get the login-shell `PATH` and their stderr is captured;
  automatic reconnect (1 s, 3 s, 8 s) after unexpected disconnects.
- **Tool definitions** (`tool_definitions.rs`): after connecting and after every
  `tools/list_changed`, the session lists the tools beside the connection (the connect does not wait)
  and compares them with what the user has seen, as JSON with sorted keys and with known secrets
  masked. The first read counts as seen. A difference stays until the user marks it as seen, also
  when the server takes it back. A read that fails or times out stores nothing.
- **Lifecycle** (`lifecycle.rs`): there are two. A 2026-07-28 server is stateless: the connection
  starts with `server/discover` and has no handshake and no session. An older server needs the
  `initialize` handshake. By default a connection probes with `server/discover` first and falls back to
  `initialize` when the server rejects the probe, ignores it (3 s, at most half the connect timeout)
  or does not survive it. Over stdio the fallback for an ignored probe goes to the same process; over
  Streamable HTTP, and after a server that did not survive the probe, it uses a new transport. A
  server that was slow to answer the probe and rejects or fails `initialize` gets `server/discover`
  once more. One connect timeout (30 s by default) covers the probe and every fallback, and the
  automatic reconnect connects the same way. A server can be pinned to a protocol version
  (`protocol_version`): a version with the handshake sends only `initialize` with that version,
  2026-07-28 sends only `server/discover`, each once and without a fallback, and the error names the
  version. A server that answers `initialize` with another version still connects; the explorer
  shows both.
- **Input requests** (`session/input_rounds.rs`): a 2026-07-28 server may answer `tools/call`,
  `prompts/get` or `resources/read` with an input request. Each request goes to the handler that
  answers the same request of an older server (dialog, roots), one after the other, then the call is
  sent again with the answers, at most 10 times. A declined or cancelled dialog, a cancelled tool call
  and the end of the session end the call. Every round is a recorded request and response; the history
  has one entry for the call.
- **OAuth** (`oauth.rs`): browser sign-in through `rmcp`'s `AuthorizationManager` (discovery, dynamic client
  registration, PKCE) with a loopback redirect listener; credentials are one keyring entry per server
  (`oauth/<server id>`) and refresh automatically.
- **Azure login** (`azure_auth.rs`): for servers behind Microsoft Entra ID, which has no dynamic client
  registration. The token comes from the user's Azure CLI or Azure Developer CLI (`azure_identity`'s
  `DeveloperToolsCredential`), for the scope in the server's protected resource metadata. It is kept in
  memory only and fetched again shortly before it expires or after a 401.
- **Placeholders** (`placeholders.rs`): `{{variable}}` in arguments, headers, URLs, and tool inputs, resolved
  from the active environment; undefined variables are reported all at once.
- **Collections** and **history** (`collections.rs`, `history.rs`): saved requests (portable JSON files
  reference servers by name) and a bounded log of everything sent; history stores arguments as entered and
  results with secrets masked.
- **Client import** (`client_import.rs`): reads `mcpServers` sections; secret-looking values move to the
  keyring.
- **MCP Registry** (`mcp_registry.rs`; `registry.rs` is the user's own servers): a read-only client of
  `GET /v0.1/servers` (latest versions, search by name, cursor), 10 s timeout, at most 10 MB per
  answer, entries read tolerantly and no entry stored. Only the **Browse registry** page sends
  requests. The address is the official one unless the user stored another: `http` or `https` without
  user name, password, query or fragment.
  An npm, PyPI or OCI package over stdio comes with a draft of a `ServerInput` (`npx`, `uvx`,
  `docker`), the names of its secret variables and the values that are missing, and a Streamable HTTP
  remote with a draft of its address and headers; any other one with the reason why **Add** is off.
  That is also so for an address that is neither `https` nor `http` to this computer or that holds a
  user name or password, and for a text with `{{` or an environment or header value that starts with
  `keyring:`, because MCP Studio would replace them with a value of the user. The page hands the
  draft to the server form through `ServerDraft`, which is read once.
- **Reference servers**: `mcp-studio-testserver` (stdio, `--http`, `--oauth`) for deterministic
  integration tests, plus compatibility tests against `@modelcontextprotocol/server-everything`. Its
  `sample`, `elicit` and `roots` tools return an `InputRequiredResult` to a 2026-07-28 client and send
  a server request to an older one (`insist`, the prompt `interview` and the resources `test://wait`,
  `test://url` and `test://insist` exercise the input requests above); `--legacy` makes it refuse
  `server/discover`; `--suspicious` adds
  tools whose definitions the security rules of the lint report, one per pattern. Over stdio,
  `--tools <file>` lets a test change the listed tools.

## Angular frontend

Angular 22 with standalone components, signals, and zoneless change detection; structure as in Bench
(`core`, `features`, `ui`); pnpm and Vitest.

| Folder                   | Contents                                                                                                 |
| ------------------------ | -------------------------------------------------------------------------------------------------------- |
| `core/`                  | `TauriIpcService` (typed wrappers generated by `tauri-specta`), event streams as signals, error handling |
| `features/servers/`      | Registry, server form, import from client configs                                                        |
| `features/mcp-registry/` | Browse registry: list, search and detail of the servers of the MCP Registry, **Add**                     |
| `features/explorer/`     | Tools, resources, and prompts of a server                                                                |
| `features/playground/`   | Tool call with schema form and JSON editor (CodeMirror 6, as in Bench)                                   |
| `features/inspector/`    | Message timeline, detail view, diff between calls                                                        |
| `features/traces/`       | Span waterfall, token and cost breakdown                                                                 |
| `features/flows/`        | Graph editor (`@foblex/flow`) and runner                                                                 |
| `ui/`                    | Shared building blocks: split panes, JSON viewer, tabs, status bar                                       |

- **Layout**: three columns like Postman — servers and collections on the left, a tabbed workspace
  in the middle, the inspector on the right or at the bottom. Dark theme first.
- **State**: signal-based stores per feature (no NgRx). Rust is the source of truth; the frontend
  holds only view state and subscribes to events.
- **Libraries**: CodeMirror 6 (JSON, Markdown, YAML); a small in-house JSON Schema form generator for
  the subset MCP tools use (instead of a heavy Formly dependency); `@foblex/flow` for the flow editor.

## Mocks

The local HTTP endpoint also serves `http://127.0.0.1:<port>/mock/<name>` (`http_proxy.rs`), with
the same checks of `Host` and `Origin` as `/mcp/<server>`. It takes `POST`, answers with
`application/json` (a notification with 202), assigns no session id. The answer to a message
comes from `mock.rs`, which knows no transport.

Over stdio a client starts `mcp-studio-proxy --mock <name>` (see [Proxy mode](#proxy-mode)). The app
reads its newline-delimited messages in `proxy.rs`, writes the answers of `mock.rs`, starts no
process. The connection ends when the client closes its input.

With the latency of a mock, `mock.rs` says how long an answer waits and the transports wait before
they send it. Other requests are answered meanwhile, over stdio on the same connection too. An answer
that still waits is dropped when its client goes away.

Both record the traffic as sessions of the mock (`sessions.origin = 'mock'`), in a task that gets the
messages through a channel, so a slow or failing write never delays or fails an answer. How requests
are grouped into sessions is in
[Recording](recording-and-observability.md#mocks).

`mock/entries.rs` lists the recorded entries without their payloads, and reads, saves and deletes one
of them. It checks an edit, so the webview only shows the reason of a refusal. The payloads cross the
IPC boundary as JSON text, because JavaScript would round large numbers.

`mock_file.rs` is the format of an exported mock: it turns a mock into text and checks a text that is
imported, and `mock.rs` stands between it, the database and the file. The format is in the
[data model](data-model.md#export-and-import).

## Proxy mode

`mcp-studio-proxy` is a small program that an MCP client starts instead of the real server
(`mcp-studio-proxy --server <name>`). It connects to the running app over a loopback TCP connection
authenticated with the token from `<app data dir>/proxy.json` and pipes stdio to it. The app starts the
real server, forwards every line unchanged, and records each JSON-RPC message in both directions
(`sessions.origin = 'proxy'`).

The first line the program sends (`Hello`) carries the token and either `server` or `mock`; the
program and `proxy.rs` declare it separately. The app answers `{"ok":true}` or an `error`, which the
program prints before it exits with code 1.

- **Development**: build the program next to the app with `cargo build -p mcp-studio-proxy`
  (or set `MCP_STUDIO_PROXY_BIN`).
- **Releases**: `pnpm bundle` builds the program for the target triple, copies it to
  `src-tauri/binaries/` and bundles it as a Tauri sidecar (`tauri.bundle.conf.json`), so it is
  installed next to the app. `mcp-studio-testserver` ships the same way; the welcome page's "Try a
  demo server" registers it (`demo_server_path` finds it, or `MCP_STUDIO_DEMO_SERVER_BIN`), and falls
  back to the MCP reference server through `npx` when it is missing.
