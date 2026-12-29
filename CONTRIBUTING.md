# Contributing to MCP Studio

Thanks for helping! This guide covers the setup, the workflow, and what a good pull request looks like.

## Setup

You need Node.js (see `.nvmrc`), pnpm, and Rust through
[rustup](https://rustup.rs): it installs the version pinned in `rust-toolchain.toml` (1.100.1).

On Linux, Tauri needs system libraries:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev libsoup-3.0-dev libssl-dev \
  libdbus-1-dev libappindicator3-dev librsvg2-dev patchelf
```

```bash
pnpm install
cargo build --workspace          # also builds the reference server and the proxy program
pnpm tauri dev                   # starts the app with hot reload
```

## Demo build

`pnpm start:demo` serves the app at <http://localhost:1422> in a plain browser, without Tauri and
without the Rust core. The `demo` build configuration replaces
`src/app/core/backend-providers.ts` with the one in `src/demo/`, which answers the commands from
fixed sample data (`src/demo/data.ts`, no clock and no randomness). The production build has no demo
code.

A command without an answer fails and its name is added to `window.__demoFailures`. When a view
starts to call a new command, answer it in `src/demo/answers.ts`. Commands that would change stored
data or reach the network are left unanswered; `baseline_save` is the exception and writes nothing.

## Screenshots

`pnpm screenshots [name...] [--out <dir>]` writes the pictures of the README and the site as
`<name>-<theme>.png` (light and dark) into `site/public/screenshots`. It builds the demo, serves it on
a local port and drives it in headless Chromium (install it once with
`pnpm exec playwright install chromium`), with a fixed clock, window and no animation, so two runs on
the same commit and machine give the same images; other machines may render fonts differently.

The views are in `scripts/screenshots/views.mjs`. A command without a demo answer fails the run with
its name, and a failed view leaves a picture in `tmp/shots/`. Run it and commit the pictures when a
view that is shown changes.

## Website

`site/` is the public site at <https://gravionlabs.github.io/mcp-studio/> (Astro Starlight with the
Helix theme), a pnpm project of its own with its own lockfile; `docs/` is not published.

```bash
pnpm --dir site install
pnpm --dir site dev       # http://localhost:4321/mcp-studio/
pnpm --dir site test
pnpm --dir site run build # fails on a dead link
```

Links between pages start with `/mcp-studio/`. `.github/workflows/pages.yml` builds the site on pull
requests and deploys it on a push to `main`. `.github/social-preview.png`, when present, is the
`og:image` of the site.

## Release builds and the CSP

`src-tauri/tauri.conf.json` holds two policies: `csp` for installed builds and `devCsp`, the same
policy plus the live-reload socket of the dev server (`ws://localhost:1420`); change them together.
`pnpm lint` ends with `helix-lint tauri`, which fails when a policy, the `style-src` exclusion below or
the minimum window size gets lost (rules:
[Tauri config](https://github.com/GravionLabs/helix/blob/main/docs/LINT.md#tauri-config)).

On desktop, Tauri adds the policy to the files it serves itself, not to the pages `pnpm tauri dev`
loads from the dev server. So CSP problems can still appear in installed builds only, where they look
like a missing stylesheet or script. Tauri adds nonces and hashes to the CSP for inline `<style>`
tags, and once a hash is present browsers ignore `'unsafe-inline'`, which blocks Angular's component
styles. That is why `style-src` is excluded with `dangerousDisableAssetCspModification`. Scripts stay
protected.
Before a release, try an installed build (or `pnpm tauri build --debug`), not only `tauri dev`.

## Layout

| Path                            | Contents                                                                      |
| ------------------------------- | ----------------------------------------------------------------------------- |
| `src/`                          | Angular frontend (`core/`, `features/`, `ui/`)                                |
| `src-tauri/`                    | Thin Tauri layer: commands, events, plugins                                   |
| `crates/mcp-studio-core/`       | Domain logic without Tauri: registry, sessions, recording, proxies, storage   |
| `crates/mcp-studio-llm/`        | LLM providers: Anthropic, OpenAI-compatible and Ollama                        |
| `crates/mcp-studio-cli/`        | Command-line program: flows, test suites, baselines (`<command> --help`)      |
| `crates/mcp-studio-proxy/`      | Program a client starts to reach a server or a mock through MCP Studio        |
| `crates/mcp-studio-testserver/` | Deterministic reference MCP server (stdio and HTTP) used by integration tests |
| `docs/`                         | Product spec, architecture, data model, and architecture decision records     |

Read `docs/specs/product-spec.md` and `docs/specs/architecture.md` first.

## Checks

Run these before opening a pull request; CI runs the same:

```bash
pnpm lint && pnpm format:check && pnpm test && pnpm build
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

`pnpm test` runs two Vitest projects: `node` for every spec, and `dom` for `*.component.spec.ts`,
which renders components with `TestBed` in happy-dom (`scripts/vitest/angular-jit.mjs` compiles them;
styles are left out). A component spec fakes the backend with `fakeIpc` of `src/testing/fake-ipc.ts`.

Integration tests are one binary per crate: `tests/it/main.rs` declares one `mod` per topic, so a new
test is a module there, not a new file directly under `tests/`. Run one topic with
`cargo test -p <crate> --test it <module>::`. A test starts a process with `command` and waits for a
condition with `wait_until` of `tests/it/support.rs`, never with a fixed `sleep`.

The frontend is formatted by [oxfmt](https://oxc.rs/docs/guide/usage/formatter.html)
(`.oxfmtrc.json`, `pnpm format`) and linted by these tools (ADR 0006 of GravionLabs/skills):

- **oxlint** (`.oxlintrc.json`) lints every `.ts` and `.js` file, with type-aware rules
  (`oxlint-tsgolint`) and the Angular class rules (`@angular-eslint/eslint-plugin` as a JS plugin).
  `pnpm lint:fix` applies the safe fixes.
- **ESLint** (`eslint.config.mjs`) lints only the Angular templates (`**/*.html`), because oxlint
  cannot parse them. So every component keeps its template in a `.html` file next to it; an inline
  `template:` outside a spec file fails `mcp-studio/no-inline-template`.
- **helix-lint** (`eslint.helix.config.mjs`, `stylelint.helix.config.mjs`) checks what the app has
  to use of Helix, as a ratchet; see [Helix ratchet](#helix-ratchet).
- A rule that is turned off or lowered carries its reason as a comment in `.oxlintrc.json`.
- `src/testing/lint-probe/` breaks known rules on purpose and is left out of `pnpm lint`;
  `src/testing/lint-probe.spec.ts` fails when oxlint, ESLint or helix-lint stops reporting one of
  them, for example after an update. oxlint, oxfmt and oxlint-tsgolint are pinned to exact versions: raise
  them together and only with a green probe.

### Helix ratchet

`pnpm lint` runs `scripts/lint/helix-ratchet.mjs`. It runs the ESLint rules of
[helix-lint](https://github.com/GravionLabs/helix/blob/main/docs/LINT.md) on every template below
`src/app/`, and its Stylelint rules on every CSS file below `src/` and on the inline `styles` of
components. One rule is of this repository: `var(--…)` is allowed only for `--h-*` and
`--json-max-height`. Disable comments are ignored.

The findings that existed when the check was added are recorded in `scripts/lint/helix-baseline/`,
which mirrors `src/app/`: one JSON file per component with the number of findings per file and rule
(`src/styles.css` is `styles.json`). A component without findings has no file. The check fails for a
new finding or a higher count, for a count below the baseline, and for a baseline file whose component
is gone.

After you fixed findings or removed a component, lower the baseline and commit it:

```bash
pnpm lint:helix:lower
```

The command never raises a number or adds an entry. When you move or rename a component, move its
baseline file along (and rename the file names inside it). **A pull request that raises a number in
the baseline is not merged**: fix the finding instead.

Types that cross the IPC boundary derive `specta::Type`. After changing them, run `pnpm bindings`
to regenerate `src/app/core/bindings.ts` (a test fails when it is stale).

## Workflow

Work is tracked as Epic → Feature → PBI → Task using GitHub sub-issues.
The title of an issue starts with its level: `[Epic]`, `[Feature]`, `[PBI]`, `[Task]` or `[Bug]`, then the summary (`[PBI] feat: short summary`).

1. Pick an open PBI (or a bug) and create a branch named `<type>/<issue>-<short-description>` from
   `release/next` (see [Releases](#releases)).
2. Write tests with the change: happy path, edge cases, and error cases. Logic that does not need
   Angular or Tauri belongs in plain functions or in `mcp-studio-core`, where it is easy to test.
3. Use [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, ...);
   the changelog is generated from them.
4. Open one pull request per PBI, **against `release/next`**, with a Conventional Commit as its
   title. Reference the PBI and its tasks with `Closes #N`; they are closed when the pull request is
   merged into `release/next`.

## Releases

There is one rolling release branch, `release/next`, and one pipeline (`.github/workflows/ci.yml`):
every pull request runs the lint, test, and Rust checks, and every merge to `main` runs the same
checks, then builds installers for all platforms, then publishes a GitHub release. A failing check
stops the release. The version comes from GitVersion. So `main` only receives releases:

- **Every pull request targets `release/next`**, not `main`. CI runs on all pull requests.
- The **release PR** `release/next` → `main` is generated and kept up to date by
  `.github/workflows/release-branch.yml`; nobody opens it by hand. Merge it with a **merge commit**
  (not squash) so the conventional commits reach the changelog. That merge publishes the release.
- Merging the release PR deletes `release/next`; the pipeline recreates it at the released commit.
- **Renovate pull requests** target `release/next` too and are merged by a person after CI is green
  (no automerge), security updates first. `.github/renovate.json5` says how they are grouped.
- Put `+semver: major` (or `minor`) in a commit message to bump that part.
- The text of the GitHub release is the changelog entry of that version, made by the same git-cliff
  configuration (`cliff.toml`), so the release page and `CHANGELOG.md` list the same items.
- `CHANGELOG.md` is generated (`pnpm changelog`, git-cliff). After each release the pipeline
  regenerates it and commits it to `main` (`chore: update the changelog`).

The app updates itself from the latest release (`latest.json`, checked only when the user clicks
**Check for updates**). [Helix](https://github.com/GravionLabs/helix/blob/main/docs/HELIX-TAURI.md)
does this: `HxStatusUpdate` in the status bar and the crate `tauri-plugin-helix`, which registers
`tauri-plugin-updater` itself; registering that one a second time fails at the start. Helix would also
check at the start; `HX_UPDATE_AUTO_CHECK` in `src/app/app.config.ts` keeps that off. The tag of the
crate in `src-tauri/Cargo.toml` is the version of the `@gravionlabs/helix-*` packages: raise them
together (`src/app/core/updater-setup.spec.ts` fails when they differ).

Update packages are signed with a Tauri updater key:

- the public key is in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`)
- the private key and its password are the repository secrets `TAURI_SIGNING_PRIVATE_KEY` and
  `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`
- **keep a backup of the private key and password**: if they are lost, installed apps can never
  update again and a new public key needs a manual reinstall

To make a new key: `pnpm tauri signer generate -w <file>`, then update the public key and both secrets.

The key was replaced once after the earlier private key was lost. Installs made with the earlier key
cannot verify updates signed with the new one and must be reinstalled by hand once.
Linux `.deb` and `.rpm` installs are updated through the package manager; the in-app updater
replaces AppImage, Windows, and macOS installs.

### macOS signing and notarization

The macOS `.app` and `.dmg` (both `aarch64` and `x86_64`) are signed with the GravionLabs Developer ID
Application certificate and notarized, so a downloaded build opens without a Gatekeeper warning.
Tauri signs the app and its sidecars (`mcp-studio-proxy`, `mcp-studio-testserver`) with the hardened
runtime, notarizes with an App Store Connect API key and staples the ticket. No entitlements are
needed (no JIT, no unsigned memory). This is separate from the updater key above. The app is
identified by `identifier` in `src-tauri/tauri.conf.json`; there is no App ID or provisioning profile.

The six repository secrets are the team-wide ones shared by every GravionLabs app (one certificate,
one API key). Their source is the 1Password item "Apple Developer ID signing (GravionLabs)":

| Secret                       | Content                                                            |
| ---------------------------- | ------------------------------------------------------------------ |
| `APPLE_CERTIFICATE`          | the certificate with its private key, base64 of `developer-id.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | the password of that `.p12`                                        |
| `APPLE_SIGNING_IDENTITY`     | `Developer ID Application: <name> (<team id>)`                     |
| `APPLE_API_ISSUER`           | the issuer id of App Store Connect (the same for the whole team)   |
| `APPLE_API_KEY`              | the key id of the App Store Connect API key                        |
| `APPLE_API_KEY_CONTENT`      | the text of the `.p8`; the workflow writes it to a file for Tauri  |

Only the macOS steps of the `build` job read them, and that job never runs for a pull request.
`scripts/macos-signing.sh plan` decides per run (tested by `scripts/macos-signing.test.sh`):

- all six secrets present: signed, notarized and stapled; afterwards `scripts/macos-signing.sh verify`
  runs `codesign --verify --deep --strict`, checks the hardened runtime of every executable, then
  `spctl -a -vv` and `xcrun stapler validate`;
- a run that publishes (on `main`) without all six: the job fails before it builds or uploads anything;
- a manual run on another branch without them: unsigned, with a warning.

Rotation (the certificate is valid for five years; the API key until revoked):

- Certificate: create a new Developer ID Application certificate at developer.apple.com (Account
  Holder only), export it with its key as a password-protected `.p12`, store it in the 1Password item,
  then `base64 -i developer-id.p12 | gh secret set APPLE_CERTIFICATE`, set
  `APPLE_CERTIFICATE_PASSWORD` and, when the name changed, `APPLE_SIGNING_IDENTITY`. Revoke the old
  certificate only after a leak: Gatekeeper then rejects the builds already signed with it.
- API key: create a new team key at App Store Connect (Users and Access, Integrations, role
  Developer), store the `.p8` in the 1Password item, `gh secret set APPLE_API_KEY_CONTENT < AuthKey_<id>.p8`,
  set `APPLE_API_KEY` to the new key id, then revoke the old key.
- Update the same secrets in every GravionLabs repository that signs, then check with a manual run
  (`gh workflow run ci.yml --ref <branch>`): the log says `macOS bundle will be signed and notarized`
  and the step "Verify the macOS signature" passes. Secrets are read when a job starts, so rerun a
  run that started before the change.

## Principles

- **Local first**: no telemetry, no network calls except to the servers and LLM providers the user
  configured, the update check the user starts themselves, the OpenTelemetry export the user turns
  on, the exact token counts the user asks Anthropic for, and the MCP Registry
  (`registry.modelcontextprotocol.io`, or the address the user sets in the settings), asked when the
  user opens **Browse registry** and while they use that page.
- **Secrets stay in the OS keyring**: the database and logs only ever contain `keyring:` references or
  masked values.
- **Rust owns connections**: the webview never spawns processes or sees credentials.
- **Nothing runs without consent**: tool calls from generated or automated flows need confirmation.

## License

By contributing you agree that your contribution is licensed under the same terms as the project:
[MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at the user's option.
