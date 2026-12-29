# MCP Studio

A desktop tool for registering, testing, debugging, and orchestrating
[Model Context Protocol](https://modelcontextprotocol.io) servers — "Postman for MCP".

Built with Tauri 2, a Rust core, and Angular 22. Everything runs locally; secrets live in your OS
keyring.

**[Download the latest release](https://github.com/GravionLabs/mcp-studio/releases/latest)** for
Windows, macOS or Linux ([install steps](#install)). The
[website](https://gravionlabs.github.io/mcp-studio/) shows the main features.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/public/screenshots/inspector-dark.png">
  <img src="site/public/screenshots/inspector-light.png" alt="MCP Studio: a connected server with its tools, and the inspector with every JSON-RPC message and the JSON of a tool call">
</picture>

> Status: 1.0. Flows, token metering, tracing, and AI assistance are in; see the
> [product spec](docs/specs/product-spec.md) for the design.

## Install

Download the file for your system from the
[latest release](https://github.com/GravionLabs/mcp-studio/releases/latest); `<version>` below is its
version number. Then make your first tool call with
[Getting started](https://gravionlabs.github.io/mcp-studio/getting-started/) on the website.

### Windows (64-bit x86)

1. Download `MCP.Studio_<version>_x64-setup.exe` (setup program) or
   `MCP.Studio_<version>_x64_en-US.msi` (Windows Installer).
2. Run it and follow the installer.

The Windows installers are not code-signed. SmartScreen may show **Windows protected your PC**:
choose **More info**, then **Run anyway**. If Windows asks whether to allow the app to make changes,
it names an **Unknown publisher**: choose **Yes**. Where Smart App Control is on, Windows can block
an unsigned installer without offering a way to run it.

### macOS

1. Download the `.dmg` for your processor: `MCP.Studio_<version>_aarch64.dmg` for Apple silicon,
   `MCP.Studio_<version>_x64.dmg` for Intel.
2. Open it and drag **MCP Studio** into **Applications**.

The app is signed with a Developer ID and notarized by Apple. On the first start macOS only says that
it was downloaded from the internet: choose **Open**.

### Linux (64-bit x86)

Download one of these files and install or run it:

- AppImage: `chmod +x MCP.Studio_<version>_amd64.AppImage`, then
  `./MCP.Studio_<version>_amd64.AppImage`. If it reports that FUSE is missing, install your
  distribution's FUSE 2 package (`libfuse2`, on Ubuntu 24.04 `libfuse2t64`).
- Debian and Ubuntu: `sudo apt install ./MCP.Studio_<version>_amd64.deb`
- Fedora and other RPM distributions: `sudo dnf install ./MCP.Studio-<version>-1.x86_64.rpm`

The Linux packages carry no package signature. An AppImage starts without a question; if your package
manager refuses the `.rpm` because it is unsigned, add `--nogpgcheck` to the `dnf` command.

## Features

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/public/screenshots/tool-call-dark.png">
  <img src="site/public/screenshots/tool-call-light.png" alt="MCP Studio: the form of the tool get_forecast with its result, beside the list of JSON-RPC messages">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="site/public/screenshots/trace-dark.png">
  <img src="site/public/screenshots/trace-light.png" alt="MCP Studio: the Traces page with a waterfall of one session and its two tool calls, one of them with an error">
</picture>

- **Register servers**: stdio (command, arguments, environment, working directory) and Streamable
  HTTP (URL, headers), with `{{variable}}` placeholders and environments. Secrets are stored in the OS
  keyring and never in the database.
- **Browse registry**: list and search (by name) the servers of the
  [MCP Registry](https://registry.modelcontextprotocol.io), a public service that is only contacted
  when you open the page, and see the packages, remotes and repository of one. **Add** on an npm, PyPI
  or OCI package that runs over stdio fills in the server form (`npx`, `uvx` or `docker`), and on a
  Streamable HTTP remote the address and the headers; you check it, complete it and save, and nothing
  is started or sent before.
  **Settings > MCP Registry** takes the address of another registry, for example the one of your
  company.
- **Explore**: capabilities, tools (with a parameter table and schemas; a tool with a user interface
  (MCP Apps) has the mark **UI**, and its `ui://` resource is listed even when the server leaves it
  out), resources (including URI
  templates), and prompts of a connected server; lists refresh when the server announces changes.
- **Test**: call tools with a form generated from the JSON Schema (or raw JSON in an editor), with
  validation, progress, and cancellation. Read resources and get prompts. Results are rendered by
  content type (text, JSON, images, audio, resources, structured content). The result of a tool with
  an `outputSchema` is checked against it: the result says "valid" or lists each violation.
- **Inspect**: a live, filterable timeline of every JSON-RPC message with durations, sizes, estimated
  token counts for tool definitions, arguments, and results, a JSON
  detail view, and a side-by-side diff of two messages. A `tools/call` response that breaks the
  `outputSchema` listed in its session is marked "invalid output", also for proxied sessions, and
  the detail lists the violations.
- **Flows**: a flow combines LLM calls and tool calls. The **Flows** page keeps a library and
  imports and exports flows as YAML files for sharing in Git Edit flows as a graph (with the YAML beside it) and run them from the Flows page: every tool call asks you first, and every run is stored and traced. The
  **Providers** page sets up the models flows use: Anthropic with your own API key, any
  OpenAI-compatible endpoint (including GitHub Models with a GitHub token), and local Ollama.
- **Trace**: every session is a trace and every tool call a span. The **Traces** page shows a
  waterfall with duration, estimated tokens, and errors per span. Optionally export spans to an
  OpenTelemetry collector (off by default; only names, timing, status, and token estimates leave
  the app).
- **Changed definitions**: MCP Studio remembers the tool definitions of each server. When a server
  later lists other ones, it shows **Definitions changed** with the differences per tool until you
  choose **Seen**.
- **Baseline**: **Save baseline…** on the page of a connected server writes its tool, resource and
  prompt definitions to a file you can commit. **Compare with baseline…** lists what differs as
  breaking, unknown or compatible, with a diff per change and the difference in tokens. A baseline
  can also hold calls from your collections with their masked responses: after you confirmed the
  list, they run again and the responses are compared by structure, or by exact values.
- **Tool quality**: every connected server is checked for vague tool descriptions, missing
  `required` fields, overlapping tools, oversized definitions, tool names another server uses too,
  and results with structured content but no declared output schema, as seen in your call history
  (offline, no model needed).
- **Tool documentation**: Markdown docs per server (purpose, parameters, examples from your call
  history, error cases) to copy or save, offline.
- **Test suites**: per server, inputs with the tool or answer a model should give, export to and
  import from YAML, and a **Compare**
  page that runs them against prompt and tool description variants (proposed by a model) with
  accuracy and tokens side by side.
- **Flow generation**: describe a goal and a model writes a flow from the tools of the servers you
  choose. It is validated before it opens in the editor and is never run unprompted.
- **Cost**: every server shows how much context its tool definitions take, and calls and sessions
  show their estimated cost. You enter the price per million tokens of the models you use on the
  **Prices** page; none are built in because they change often. Token counts are estimates; with an
  Anthropic API key, **Count exactly** in the inspector replaces a message's estimate with the exact
  count (only when you click).
- **Record real clients**: route Claude Code, Claude Desktop, GitHub Copilot, OpenCode, or another
  client through MCP Studio with a local stdio proxy or HTTP proxy and watch the traffic.
  Ready-made configuration snippets included (see [Record a real client](#record-a-real-client)).
- **Keyboard shortcuts**: `?` opens **Settings > Keyboard shortcuts**, which lists the fixed
  commands with their keys; record other keys, remove them or go back to the default.
- **Command palette**: `Ctrl+K` (`Cmd+K` on macOS) finds every page, the common actions
  (theme, inspector), your servers (to open, connect or disconnect them), the tools of the connected
  servers, your saved requests, flows and test suites with fuzzy search; what you used last stands
  first. A flow opens in the editor, its **Run** entry opens its run panel without starting it, and a
  suite opens with its server chosen. Opening the palette reads flows and suites again and asks each
  connected server for its lists, if they are not loaded yet.
- **Keyboard**: `Ctrl+Enter` runs the tool of the open playground, `Ctrl+Shift+F` searches the
  payloads of the inspector, and `J` and `K` select its next and previous message (`Cmd` instead of
  `Ctrl` on macOS).
- **Updates**: **Check for updates** in the status bar installs signed updates from GitHub releases.
  Nothing is checked in the background.
- **Export a session**: **Export session…** in the inspector writes one recorded session to a JSON
  file. Secrets of the server, authorization and cookie headers, bearer tokens and values under keys
  such as `password` or `apiKey` are masked, and you see how many before the file is written. You can
  add your own text patterns (regular expressions) and JSON paths to mask in arguments and results.
  Message contents can still be confidential.
- **Import a session**: **Import session…** opens such a file in the inspector, read-only and marked
  as imported with the names of the file and the server. **Sessions…** lists all sessions and removes
  imported ones. The history retention applies to the imported messages too, by their own times.
- **Mock a server**: **Create mock…** under **Sessions…** copies the answered requests of a session
  and serves them over stdio and at `http://127.0.0.1:<port>/mock/<name>` while the app runs, without
  the real server. The **Mocks** page lists, exports, imports and removes them and leads to their
  options and recorded entries (see [Mock a server](#mock-a-server)).
- **Collections and history**: save requests in folders, share them as JSON files, and rerun anything
  from the history.

## Record a real client

MCP Studio can sit between a real client and a server, record every JSON-RPC message in both
directions, and forward the bytes unchanged. Use it to see exactly what Claude Code, Claude Desktop,
GitHub Copilot, or OpenCode send to your server.

1. **Start MCP Studio and keep it running.** The proxy only works while the app is open. In
   development, `cargo build --workspace` also builds the proxy program, then run `pnpm tauri dev`.
2. **Register the real server** (or import it from a Claude config with the import button).
3. **Open the server's detail page** and scroll to **Record a real client**.
4. **Choose your client**, pick a setup variant (for Claude: the `claude mcp add` command,
   `.mcp.json`, or Claude Desktop), and press **Copy**.
5. **Put the snippet into the client's configuration** and restart the client if it needs it.
6. **Use the client as usual**, for example let it call a tool of the server.
7. **Watch the traffic** in the inspector. Recorded sessions are stored with origin `proxy`.

How the two transports work:

- **stdio servers**: the client starts `mcp-studio-proxy --server <name>` instead of the real server.
  That program connects to the running app, which starts the real server and records and forwards
  everything.
- **HTTP servers**: the client talks to `http://127.0.0.1:<port>/mcp/<server>`; MCP Studio forwards
  to the real URL and adds the server's headers.

If the panel says that `mcp-studio-proxy` was not found, run `cargo build -p mcp-studio-proxy` or
set `MCP_STUDIO_PROXY_BIN` to its path.

To try it without a real client, use "Try a demo server" on the welcome page. It registers the test
server that ships with the app (`mcp-studio-testserver`, stdio; `--http <port>` for HTTP); call its
`echo` and `add` tools. In development the page uses `target/debug/mcp-studio-testserver` when it
exists (set `MCP_STUDIO_DEMO_SERVER_BIN` to point elsewhere) and otherwise the MCP reference server
through `npx`. The design is described in
[Recording, proxy, token metering, and tracing](docs/specs/recording-and-observability.md).

## Mock a server

A mock answers from a recorded session, so a client can be tried without the real server.

1. Record a session, or import one.
2. In the inspector choose **Sessions…**, then **Create mock…**, and give it a name (unique without
   regard to case).
3. On the **Mocks** page open **Connect a client**, choose the transport and the client, and copy the
   configuration. Over stdio the client starts `mcp-studio-proxy --mock <name>`; over Streamable HTTP
   it uses the address of the mock. MCP Studio must be running in both cases.

The inspector shows what clients ask a mock, live and with one session per client; **Sessions…** lists
them under the name of the mock. A request the mock had no recorded response for is marked **no
match**, so you see what the recording lacks; **no match, fallback** says that the fallback answered
it. These sessions cannot be exported or made into another mock. The history retention applies to
them, and removing the mock removes them.

The mock keeps its own copy, so it stays when the history retention removes the session. It answers a
request with the response recorded for the same method and parameters (the order of keys and
`params._meta` do not count), the first one when it was recorded more than once. `ping` is always
answered. A method that was not recorded gets the error -32601, other parameters the error -32602.
This also holds for the handshake: a client that sends `initialize` with another protocol version,
other capabilities or another name or version of itself than the recorded one gets an error. The
**Mocks** page says which handshake a mock holds. Secrets are masked in recordings, so a request
that carries one does not match. Requests the server sent on its own (sampling, progress, list
changes) are not replayed.

**Options** of a mock on the **Mocks** page change two things, from the next request on, also for a
client that is connected already:

- **Unmatched requests get** an error (the default), or the first response: a `tools/call`,
  `resources/read` or `prompts/get` with other parameters gets the first recorded response of the same
  tool, URI or prompt. Without one, and for every other method, it still gets the error.
- **Answers take as long as recorded**, at most 60 seconds (off by default). Other requests are
  answered meanwhile, and a client that goes away gets no more answer.

**Recorded entries** on the same page lists the recorded requests with method, name and duration.
**Edit** opens the parameters and the response of one as JSON; the response has either `result` or
`error`. **Delete** removes the entry for good. Both change only the mock, not the session it was made
of, and apply to the next request, also of a client that is connected already.

To share a mock, for example in Git, **Export…** on the **Mocks** page writes it with its options and
responses to one JSON file, and **Import mock…** makes a new mock of such a file. An unchanged mock
gives the same file. When its name is taken, the new mock gets a number (`<name> 2`), and the existing
one stays as it is. Authorization, cookie and API key headers, bearer tokens and values under keys such
as `password` or `apiKey` are masked in the file as in an exported session, so a request that carries
one does not match in the imported mock. The responses can still be confidential.

## Run flows in CI

`mcp-studio-cli` runs a [flow file](docs/specs/flows.md) without the app, for scripts and CI. It
keeps everything in memory and writes nothing to disk but the report you ask for with `--junit`. It is not part of the installers: build or
install it with Rust 1.100 or newer and a C compiler.

```bash
# Install from the repository; add `--rev <commit>` to pin a version
cargo install --locked --git https://github.com/GravionLabs/mcp-studio mcp-studio-cli

# Or build it in a checkout; the program is target/release/mcp-studio-cli
cargo build --release -p mcp-studio-cli
```

### An example

The servers a flow names come from a client config in the `mcpServers` format. This `servers.json`
starts the test server of this repository (`cargo install --locked --path
crates/mcp-studio-testserver`), which stands for your server:

```json
{
  "mcpServers": {
    "test": {
      "command": "mcp-studio-testserver",
      "env": { "API_TOKEN": "keyring:api-token" }
    }
  }
}
```

The flow `flow.yaml` calls its `echo` tool:

```yaml
version: 1
name: echo a message
inputs:
  message: { type: string }
steps:
  - id: call
    type: tool
    server: test
    tool: echo
    arguments:
      message: "{{ inputs.message }}"
outputs:
  answer: "{{ steps.call.result }}"
```

```sh
export MCP_STUDIO_SECRET_API_TOKEN=example-token
mcp-studio-cli run flow.yaml --servers servers.json --input message=hello --allow-tools
mcp-studio-cli run flow.yaml --servers servers.json --input message=hello --allow-tools --format json
```

`--input <name>=<value>` sets an input of the flow (repeat it for more), and `--timeout <seconds>`
cancels a run that takes longer. `mcp-studio-cli run --help` lists every option.

### Secrets

A `keyring:<name>` value in the servers file is not read from your keyring but from the environment
variable `MCP_STUDIO_SECRET_<NAME>`: the name in upper case, every other character than a letter or
digit as `_` (`keyring:api-token` is `MCP_STUDIO_SECRET_API_TOKEN`). The keys of the models a flow
asks may also come from `ANTHROPIC_API_KEY` and `OPENAI_API_KEY`. A server only gets the secrets its
definition names; it does not inherit the `MCP_STUDIO_SECRET_*` variables. Servers that sign in with
OAuth or the Azure login are not supported.

Secret values are printed as `••••••••`, in both formats. This covers the secrets the servers file
references, the model keys, and values written in clear text (four characters or more) under a name
that looks like a secret. A value that a server changes before it returns it, for example encodes or
splits, is not recognized.

### Allowing tools

Nothing runs without consent, and in CI there is nobody to ask: without `--allow-tools` every tool
call is denied and the run fails. With it every call of the flow is allowed, also the calls a model
chooses, so only run flows and servers you trust. Questions that a server asks (sampling,
elicitation) are declined.

### Exit codes

| Code | Meaning                                                                                                                                           |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0    | the run succeeded                                                                                                                                 |
| 1    | the run failed or was cancelled (a step failed, a tool call was denied, Ctrl-C, timeout)                                                          |
| 2    | usage or configuration error: unreadable file, invalid flow, unknown server, missing secret, wrong input, a `--junit` file that cannot be written |

### JSON output

With `--format json` (the default is `text`) stdout holds one JSON object and nothing else; warnings
and hints go to stderr. After exit code 2 no run started and stdout is empty (but see
[JUnit report](#junit-report) for a report that cannot be written). The second command
above prints this, here spread over several lines:

```json
{
  "version": 1,
  "status": "succeeded",
  "error": null,
  "outputs": { "answer": "hello" },
  "steps": [
    {
      "id": "inputs",
      "status": "succeeded",
      "durationMs": 1,
      "error": null,
      "output": { "message": "hello" }
    },
    {
      "id": "call",
      "status": "succeeded",
      "durationMs": 3,
      "error": null,
      "output": {
        "content": [{ "type": "text", "text": "hello" }],
        "isError": false,
        "result": "hello",
        "structured": null
      }
    },
    {
      "id": "outputs",
      "status": "succeeded",
      "durationMs": 1,
      "error": null,
      "output": { "answer": "hello" }
    }
  ]
}
```

| Field                | Value                                                                        |
| -------------------- | ---------------------------------------------------------------------------- |
| `version`            | `1`. It rises when a field changes its meaning or is removed                 |
| `status`             | `succeeded`, `failed` or `cancelled`                                         |
| `error`              | why the run did not succeed, else `null`                                     |
| `outputs`            | the outputs of the flow by name; `null` when the run did not succeed         |
| `steps`              | the steps the run reached, in order; a step after a failure is not listed    |
| `steps[].id`         | the `id` of the step; `inputs` and `outputs` for those of the flow           |
| `steps[].status`     | `succeeded`, `failed`, `skipped` (a condition jumped over it) or `cancelled` |
| `steps[].durationMs` | milliseconds, or `null` when the step did not end                            |
| `steps[].error`      | the error of the step, else `null`                                           |
| `steps[].output`     | what the step produced, by the type of the step; `null` without an output    |

A later version may add fields without raising `version`.

### GitHub Actions

With `flow.yaml` and `servers.json` in your repository, and your server installed by an earlier step:

```yaml
- uses: dtolnay/rust-toolchain@stable
- run: cargo install --locked --git https://github.com/GravionLabs/mcp-studio mcp-studio-cli
- run: >
    mcp-studio-cli run flow.yaml --servers servers.json --input message=hello
    --allow-tools --timeout 300 --format json > result.json
  env:
    MCP_STUDIO_SECRET_API_TOKEN: ${{ secrets.API_TOKEN }}
```

The step fails when the run does, with the exit codes above; `result.json` then holds the error.

### JUnit report

`--junit <file>` of `run` and `test` also writes a JUnit XML report, next to whatever `--format`
prints, so a CI system can show the run as tests:

- A flow is one `<testsuite>` with its name and one `<testcase>` per step the run reached, with its
  duration. A failed step has a `<failure>`, a cancelled one an `<error>`, a skipped one `<skipped>`.
- A suite is one `<testsuite>` with its name and one `<testcase>` per case, named by the start of its
  input. A failed case has a `<failure>` with the expectation and what the model did, a case whose
  model call failed or was cancelled an `<error>`.
- A run that fails without such a step or case, for example because the server cannot be connected,
  has a `<testcase name="run">` with an `<error>`.

Secrets are masked as in the other output, and control characters are removed. The file is written
also when the run fails. A file that cannot be created ends the program with exit code 2 before
anything runs; one that cannot be written after the run ends it with exit code 2 too.

In GitHub Actions, upload the report also when the run fails:

```yaml
- run: >
    mcp-studio-cli test suite.yaml --servers servers.json
    --model anthropic:claude-sonnet-5-5 --junit report.xml
  env:
    ANTHROPIC_API_KEY: ${{ secrets.ANTHROPIC_API_KEY }}
- uses: actions/upload-artifact@v7
  if: always()
  with:
    name: mcp-studio-report
    path: report.xml
```

### Test suites

`mcp-studio-cli test` runs every case of a suite file (the YAML the app exports) and tells whether
the model would call the tool you expect:

```yaml
kind: mcp-studio-suite
version: 1
name: smoke
server: test
cases:
  - input: Please echo the word hello
    expectation: { kind: tool, name: echo }
```

```sh
mcp-studio-cli test suite.yaml --servers servers.json --model anthropic:claude-sonnet-5-5
```

The server the suite names is taken from `servers.json`, a client config in the `mcpServers` format,
and connected; its tools are offered to the model, but none is called, so there is no
`--allow-tools`. The model is `anthropic:<model>` (or just `<model>`), `openai:<model>` or
`ollama:<model>`, with `--openai-url` and `--ollama-url` for other addresses. Its key comes from
`ANTHROPIC_API_KEY`, `OPENAI_API_KEY` or `MCP_STUDIO_SECRET_<NAME>`; an OpenAI-compatible endpoint
of your own may need none. A `keyring:<name>` value in `servers.json` is read from
`MCP_STUDIO_SECRET_<NAME>`. Every case is one model request, which a paid API charges for.

The output is one line per case, then `passed/total` and the tokens the provider reported;
`--format json` prints one object with `version: 1` instead. `--timeout <seconds>` cancels a run
that takes longer. The exit code is 0 when every case passed, 1 when a case failed or errored (or
the server could not be connected, or the run was cancelled) and 2 for usage and configuration
errors, such as an unknown server, a missing key, an invalid file, a suite without cases or a `--junit` file that cannot be
written. [`--junit`](#junit-report) writes the cases as a JUnit report.

## Compare a server with a baseline in CI

`mcp-studio-cli compare` connects to a server, compares its tools, resources and prompts with a
baseline file and fails on a change that breaks clients. The baseline is the file the app saves from a
server's page; keep it in your repository. Install the program as described under
[Run flows in CI](#run-flows-in-ci).

```sh
mcp-studio-cli compare baseline.json --servers servers.json --write   # create or renew the baseline
mcp-studio-cli compare baseline.json --servers servers.json           # compare the server with it
```

`servers.json` is a client config in the `mcpServers` format, with secrets as described under
[Secrets](#secrets). When it defines more than one server, name one with `--server <name>`.

- `--fail-on breaking|unknown|any` sets which changes count: the breaking ones (the default), also
  those the rules cannot judge, or every change.
- The calls of a baseline are real tool calls, so they run only with `--allow-tools`. Without it they
  are skipped and the output says how many. A call with a `{{variable}}` cannot run from the command
  line: with `--allow-tools` it ends the program with exit code 2.
- `--write` saves the baseline of the server instead of comparing. The calls of an existing file are
  kept: with `--allow-tools` they run and their new responses are stored, without it they stay as
  they are.
- `--format json` prints one object and nothing else: `version` (`1`), `server`, `failOn`, `failed`,
  `changes` (each with `kind`, `subject`, `name`, `path`, `impact`, `message` and, for a call,
  `values`) and `callsSkipped`.
- `--junit <file>` writes one test case per tool, failed when the tool or one of its calls has a
  change that counts. Such a change of the server, a resource or a prompt has a test case of its own.
  When the comparison cannot be made after the file was created, the file holds one errored case
  `run`.
- `--timeout <seconds>` gives up after that time.

| Code | Meaning                                                                                                                             |
| ---- | ----------------------------------------------------------------------------------------------------------------------------------- |
| 0    | no change that counts, or with `--write` the file was written                                                                       |
| 1    | at least one change that counts                                                                                                     |
| 2    | the comparison could not be made: usage error, unreadable or invalid file, unknown server, missing secret, no connection, a timeout |

`mcp-studio-cli compare --help` lists every option. In GitHub Actions, with `baseline.json` and
`servers.json` in your repository and your server installed by an earlier step:

```yaml
- uses: dtolnay/rust-toolchain@stable
- run: cargo install --locked --git https://github.com/GravionLabs/mcp-studio mcp-studio-cli
- run: >
    mcp-studio-cli compare baseline.json --servers servers.json --junit compare.xml
  env:
    MCP_STUDIO_SECRET_API_TOKEN: ${{ secrets.API_TOKEN }}
- uses: actions/upload-artifact@v7
  if: always()
  with:
    name: mcp-studio-compare
    path: compare.xml
```

## Documents

- [Product spec](docs/specs/product-spec.md)
- [Architecture](docs/specs/architecture.md)
- [Data model](docs/specs/data-model.md)
- [Recording, proxy, token metering, and tracing](docs/specs/recording-and-observability.md)
- [Prompt flows](docs/specs/flows.md)
- [AI assistance](docs/specs/ai-assistance.md)
- [ADR 0001 — Stack and architecture](docs/adr/0001-stack-and-architecture.md)
- [ADR 0002 — Record at the rmcp transport layer](docs/adr/0002-recording-at-the-rmcp-transport-layer.md)

## For contributors

See [CONTRIBUTING.md](CONTRIBUTING.md) for the workflow and the checks.

### Getting started

See [CONTRIBUTING.md](CONTRIBUTING.md) for the toolchain and the Linux system packages. Then:

```bash
pnpm install
cargo build --workspace
pnpm tauri dev
```

`pnpm bundle` builds installers including the proxy program and the test server as sidecars
(`pnpm sidecars` builds just those).

### Agent skills

The stack skills from [GravionLabs/skills](https://github.com/GravionLabs/skills) are committed in
`.agents/skills` and `.claude/skills` and pinned in `skills-lock.json`. Update them with
`npx skills update`; `/skills-manage` installs the skills of a new stack.

### Issue hierarchy

Work is tracked as Epic → Feature → PBI → Task using GitHub's native sub-issues.

## License

Licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
