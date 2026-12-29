# AI Assistance

Helpers that improve how tools are described and used. Nothing here runs a model or sends data
anywhere unless a section says so.

## Tool lint

Models choose tools by reading their names, descriptions, and parameters, so a vague or bloated
definition costs accuracy and context. The lint checks the tools of a connected server offline, with
heuristics, and shows the result on the server page ("Tool quality"). Findings are hints, not proof.

| Rule                   | Severity | Reported when                                                                                                                                                                                                                   |
| ---------------------- | -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `missingDescription`   | error    | the tool has no description (or only blanks)                                                                                                                                                                                    |
| `vagueDescription`     | warning  | fewer than 4 words, only the words of the name (`list_issues`: "Lists the issues"), or a vague word such as _various_, _stuff_, _helper_                                                                                        |
| `unknownRequired`      | error    | `required` names a parameter that is not declared                                                                                                                                                                               |
| `missingRequired`      | warning  | the schema declares parameters but marks none as required                                                                                                                                                                       |
| `undescribedParameter` | info     | parameters without a description (listed in one finding per tool)                                                                                                                                                               |
| `overlappingTools`     | warning  | two descriptions share at least 60 % of their distinctive words (one finding per pair)                                                                                                                                          |
| `oversizedDefinition`  | warning  | one definition takes more than about 1200 estimated tokens                                                                                                                                                                      |
| `oversizedServer`      | warning  | all definitions together take more than about 12000 estimated tokens                                                                                                                                                            |
| `instructionToModel`   | warning  | a text asks to ignore other instructions or to keep something from the user, has a tag such as `<IMPORTANT>`, orders to call another tool of the server first, or names a file that holds secrets (`~/.ssh`, `.env`, key files) |
| `suspiciousText`       | error    | a text has zero-width, bidirectional control or Unicode tag characters; joiners in emoji and in scripts such as Persian, and the flags of England, Scotland and Wales, are ordinary                                             |
| `suspiciousText`       | warning  | a text has a string of 40 or more characters that looks like base64, or at least 100 blank characters or 10 line breaks with text after them                                                                                    |
| `contradictoryHint`    | error    | `readOnlyHint` is `true` on a tool whose name has a verb for writing or deleting                                                                                                                                                |
| `missingHint`          | info     | such a tool has neither `readOnlyHint` nor `destructiveHint`                                                                                                                                                                    |
| `undeclaredOutput`     | info     | the history shows a successful call that returned `structuredContent`, but the tool declares no `outputSchema`                                                                                                                  |
| `nameCollision`        | warning  | another server offers a tool of the same name, ignoring case, `-` and `_` (one finding per tool, naming those servers)                                                                                                          |

The four rules `instructionToModel`, `suspiciousText`, `contradictoryHint` and `missingHint` are about
**security**. The server page and the generated documentation list their findings in a group "Security".

`instructionToModel` and `suspiciousText` read the name, title and description of a tool and every name, title
and description in its `inputSchema`, however deeply nested. Each of their findings quotes the place, with
invisible characters written as `U+XXXX`, and says why it may be a risk. Harmless text can match, and text
written to evade the patterns (another language, other words) is not found.

The two rules about the hints matter because clients use `readOnlyHint` and `destructiveHint` to decide whether
to ask the user. They read the name only, not the description, and match the verbs `create`, `delete`,
`destroy`, `drop`, `edit`, `erase`, `insert`, `purge`, `remove`, `send`, `update` and `write` as whole words of a
snake, kebab or camel case name: `list_deleted_items`, `updated_since` and `get_created_at` give no finding.
No tool is called to see what it does.

Words are compared in lower case, split at `_`, `-` and camelCase, without common stop words and with
a crude stem (`lists`, `listed` and `list` are one word). Token counts are the offline estimates of the
inspector. The thresholds are constants in `crates/mcp-studio-core/src/lint.rs`.

`undeclaredOutput` is the one rule that looks beyond the definitions: it reads the recorded
`tools/call` entries of the server once per lint, and only successful ones. Without such an entry
(no history, history deleted, or a result too large to be stored) it reports nothing. A declared
schema helps clients: they can validate the result and know its fields before the first call. The
generated documentation does not include this rule.

`nameCollision` compares with the tool definitions MCP Studio stored at the last read of each other
server, so those servers need not be connected. A server whose tools were never read is not compared,
and a removed one is gone with its definitions. A client that has two tools of one name may call the
wrong one, and a hostile server can use that to shadow a tool. The generated documentation does not
include this rule, as it depends on the servers on this machine.

## Tool documentation

For a connected server, **Documentation** on its page writes Markdown that can be previewed, copied,
or saved as a `.md` file. It needs no model and sends nothing anywhere; it is built from:

- **the tool definitions**: title and description (purpose), the parameters as a table (type, whether
  required, description, allowed values, default, range; nested objects as `parent.child`), the
  output schema, and the hints the server gives (read-only, destructive, ...)
- **the recorded calls** of the server in the history: up to 3 recent successful calls per tool with
  distinct arguments, shown with the arguments and the start of the result (400 characters), and the
  different error messages with how often and when they happened. History results are already
  masked and size limited when they are stored. Cancelled calls are ignored.
- **the lint** of the tool: a "Security" list for the security findings, and a "Documentation gaps"
  list for the other warnings and errors (such as a missing or vague description). Security findings of
  every severity are listed

Text of the definitions is escaped where it could be read as HTML.

Tools are sorted by name and the text is deterministic for the same input apart from the date line,
so it can be kept in Git and diffed.

## Test suites

Suites are saved per server (**Suites** in the activity bar) and are the input of the variant comparison.
A suite has a name, an optional **system prompt** that is tested together with the tool descriptions,
and cases. A case holds:

- an **input**, written as a user would ask it ("Which issues are open in a/b?")
- an **expectation**: the model calls a given **tool** first, calls **no tool**, or **answers** with
  text that contains a given string (ignoring case)
- optional notes

Saving replaces the whole suite; cases that are sent back with their id keep it. A suite stays with
its server and is removed with it. A suite may have no cases yet. Names, inputs, and the tool name or
answer text are required.

A saved suite can be exported to a YAML file (**Export…**) and imported again (**Import…**), for
example to keep it in a repository:

```yaml
kind: mcp-studio-suite
version: 1
name: smoke
server: github
systemPrompt: Be brief.
cases:
  - input: Which issues are open in a/b?
    expectation: { kind: tool, name: list_issues } # or { kind: noTool }
    notes: the common question
  - input: Which repository is this?
    expectation: { kind: answer, contains: a/b }
```

The file names the server and holds no ids. An import always creates a new suite on the server of
that name (ignoring case); a name that server already has gets a number. A file whose server does
not exist, of another `kind` or `version`, with unknown keys (outside an expectation) or with a
missing value is rejected, and nothing is stored.

`mcp-studio-cli test <suite.yaml> --servers <file> --model <provider:model>` runs such a file
without the app: the server of that name (with the same case) is taken from a `mcpServers` config,
and each case is checked like the baseline of a comparison. A file without cases is rejected.
`--junit <file>` also writes the cases as a JUnit XML report. See `test --help`.

## Variant comparison

The **Compare** page runs a test suite against variants of the system prompt and the tool
descriptions and shows accuracy and tokens side by side.

- A variant is a label, an optional system prompt, and replacement descriptions for named tools. The
  baseline is the server as it is.
- Each case is one model call with the server's tool definitions; tools are never called. A case
  passes when the first tool call (or answer) matches the expectation.
- **Propose variants** asks the model for three variants aimed at the cases the baseline fails.
  Proposals that name unknown tools are dropped. The tool definitions and failing cases are sent to
  the provider you chose.
- The table shows accuracy, passed cases, input and output tokens, and the estimated size of the tool
  definitions; the most accurate variant (then the cheapest) is marked. A matrix lists what the model
  did per case and variant. Proposed variants can be copied as Markdown.

## Flow generation

**Generate a flow from a goal** on the Flows page turns a sentence into a flow.

- You describe the goal and choose the servers whose tools the flow may use (they are connected on
  demand) and the model.
- One model call gets the goal, the flow format, and a short description of every tool (name,
  description, parameter names and types, required parameters). The goal and these definitions are
  sent to the provider of that model. Tools are only described, never called.
- The answer is parsed (unknown keys are errors) and validated with the same checks that run before a
  flow runs: servers, tools, required arguments, argument types, references, cycles. If there are
  problems, the model gets one chance to repair them (a second call).
- A flow without problems is saved to the library and opened in the graph editor. A flow with
  problems is **not** opened: the problems and the model's YAML are shown instead.
- Generating never runs a flow. Running it is a separate step and still asks before every tool call.
