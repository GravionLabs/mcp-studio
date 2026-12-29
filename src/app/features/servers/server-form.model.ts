import type {
  McpRegistryDraft,
  McpRegistryMissingArg,
  McpRegistryMissingEnv,
  McpRegistryMissingHeader,
  ServerInput,
  TransportKind,
} from "../../core/bindings";
import type { KeyValueRow } from "../../ui/key-value-editor/key-value-row";
import type { SecretWrite } from "../../ui/key-value-editor/key-value-rows";
import { recordToRows, rowsToRecord } from "../../ui/key-value-editor/key-value-rows";

export type { KeyValueRow, SecretWrite };

/** What a package (`args`, `env`) or a remote (`url`, `headers`) of the MCP Registry leaves open. */
interface MissingValues {
  args: McpRegistryMissingArg[];
  env: McpRegistryMissingEnv[];
  url: McpRegistryMissingArg[];
  headers: McpRegistryMissingHeader[];
}

const NOTHING_MISSING: MissingValues = { args: [], env: [], url: [], headers: [] };

/** Editable form state; text areas hold raw strings until submit. */
export interface ServerFormState {
  name: string;
  transport: TransportKind;
  command: string;
  args: string;
  cwd: string;
  env: KeyValueRow[];
  url: string;
  headers: KeyValueRow[];
  tags: string;
  /** The HTTP server needs OAuth 2.1 sign-in in the browser. */
  oauth: boolean;
  /** Client ID registered by hand (Microsoft Entra ID has no dynamic registration). */
  oauthClientId: string;
  /** Space-separated scopes; empty uses what the server advertises. */
  oauthScopes: string;
  /** Fixed loopback redirect port as text; empty picks a free one. */
  oauthCallbackPort: string;
  /** The HTTP server (Microsoft Entra ID) takes its token from the user's Azure login. */
  azureCredentials: boolean;
  /** Folders offered to the server as its roots, one per line. */
  roots: string;
  /** The protocol version to connect with; empty is automatic. */
  protocolVersion: string;
  /** Values an entry of the MCP Registry needs; each is a problem until the user gives it. */
  missing: MissingValues;
}

/**
 * The protocol versions a server can be pinned to, newest first: `ProtocolVersion::KNOWN_VERSIONS`
 * of rmcp (a test of the core compares the two).
 */
export const PROTOCOL_VERSIONS: readonly string[] = [
  "2026-07-28",
  "2025-11-25",
  "2025-06-18",
  "2025-03-26",
  "2024-11-05",
];

/** What the version select offers; a stored version this app does not know stays visible. */
export function protocolOptions(selected: string): { value: string; label: string }[] {
  const unknown = selected !== "" && !PROTOCOL_VERSIONS.includes(selected);
  return [
    { value: "", label: "Automatic (newest)" },
    ...PROTOCOL_VERSIONS.map((value) => ({ value, label: value })),
    ...(unknown ? [{ value: selected, label: `${selected} (unknown)` }] : []),
  ];
}

/** The address of Azure DevOps MCP servers; the organization name is appended. */
export const AZURE_DEVOPS_URL = "https://mcp.dev.azure.com/";

export function emptyForm(transport: TransportKind = "stdio"): ServerFormState {
  return {
    name: "",
    transport,
    command: "",
    args: "",
    cwd: "",
    env: [],
    url: "",
    headers: [],
    tags: "",
    oauth: false,
    oauthClientId: "",
    oauthScopes: "",
    oauthCallbackPort: "",
    azureCredentials: false,
    roots: "",
    protocolVersion: "",
    missing: NOTHING_MISSING,
  };
}

/** The roots in a text area: one absolute folder path or `file://` address per line. */
export function parseRoots(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line !== "");
}

/** Whether a root is something the server can use: a `file://` address or an absolute path. */
export function isRoot(root: string): boolean {
  return (
    /^file:\/\/\S/i.test(root) ||
    root.startsWith("/") ||
    /^[A-Za-z]:[\\/]/.test(root) ||
    root.startsWith("\\\\")
  );
}

/**
 * Splits a command line into arguments, honoring single quotes, double quotes, and backslash escapes.
 * Unterminated quotes take the rest of the line.
 */
export function parseArgs(line: string): string[] {
  const args: string[] = [];
  let current = "";
  let inToken = false;
  let quote: '"' | "'" | null = null;
  for (let i = 0; i < line.length; i++) {
    const char = line[i] as string;
    if (quote) {
      if (char === quote) quote = null;
      else if (char === "\\" && quote === '"' && i + 1 < line.length) current += line[++i];
      else current += char;
    } else if (char === '"' || char === "'") {
      quote = char;
      inToken = true;
    } else if (char === "\\" && i + 1 < line.length) {
      current += line[++i];
      inToken = true;
    } else if (/\s/.test(char)) {
      if (inToken) args.push(current);
      current = "";
      inToken = false;
    } else {
      current += char;
      inToken = true;
    }
  }
  if (inToken) args.push(current);
  return args;
}

/** Inverse of {@link parseArgs}: quotes arguments that need it. */
export function formatArgs(args: string[]): string {
  return args
    .map((arg) =>
      arg === "" || /[\s"'\\]/.test(arg) ? `"${arg.replace(/(["\\])/g, "\\$1")}"` : arg,
    )
    .join(" ");
}

/** Converts the form to a server input plus the secret writes needed before saving it. */
export function formToInputWithSecrets(
  form: ServerFormState,
  newSecretName: () => string = () => crypto.randomUUID(),
): { input: ServerInput; writes: SecretWrite[] } {
  const writes: SecretWrite[] = [];
  return { input: buildInput(form, newSecretName, writes), writes };
}

export function formToInput(form: ServerFormState): ServerInput {
  return formToInputWithSecrets(form).input;
}

function buildInput(
  form: ServerFormState,
  newSecretName: () => string,
  writes: SecretWrite[],
): ServerInput {
  const oauth = form.transport === "http" && form.oauth;
  const azure = form.transport === "http" && form.azureCredentials && !oauth;
  return {
    name: form.name.trim(),
    transport: form.transport,
    command: form.command.trim() || null,
    args: parseArgs(form.args),
    env: rowsToRecord(form.env, newSecretName, writes),
    cwd: form.cwd.trim() || null,
    url: form.url.trim() || null,
    headers: rowsToRecord(form.headers, newSecretName, writes),
    tags: form.tags
      .split(",")
      .map((t) => t.trim())
      .filter((t) => t !== ""),
    oauth: form.transport === "http" && form.oauth,
    oauthClientId: oauth ? form.oauthClientId.trim() || null : null,
    oauthScopes: oauth || azure ? form.oauthScopes.trim() || null : null,
    oauthCallbackPort: oauth ? parsePort(form.oauthCallbackPort) : null,
    azureCredentials: azure,
    roots: parseRoots(form.roots),
    protocolVersion: form.protocolVersion || null,
  };
}

export function inputToForm(input: ServerInput): ServerFormState {
  return {
    name: input.name,
    transport: input.transport,
    command: input.command ?? "",
    args: formatArgs(input.args),
    cwd: input.cwd ?? "",
    env: recordToRows(input.env),
    url: input.url ?? "",
    headers: recordToRows(input.headers),
    tags: input.tags.join(", "),
    oauth: input.oauth ?? false,
    oauthClientId: input.oauthClientId ?? "",
    oauthScopes: input.oauthScopes ?? "",
    oauthCallbackPort: input.oauthCallbackPort?.toString() ?? "",
    azureCredentials: input.azureCredentials ?? false,
    roots: (input.roots ?? []).join("\n"),
    protocolVersion: input.protocolVersion ?? "",
    missing: NOTHING_MISSING,
  };
}

/** The form for a package or a remote of the MCP Registry; `taken` are the names of the user's servers. */
export function draftToForm(draft: McpRegistryDraft, taken: readonly string[]): ServerFormState {
  return {
    ...inputToForm(draft.input),
    name: freeName(draft.input.name, taken),
    env: draftRows(draft.input.env, draft.secretEnv),
    headers: draftRows(draft.input.headers, draft.secretHeaders).map((row) => {
      const open = draft.missingHeaders.find((header) => header.name === row.key);
      if (!open) return row;
      return { ...row, placeholder: open.pattern ?? undefined, optional: !open.required };
    }),
    missing: {
      args: draft.missingArgs,
      env: draft.missingEnv,
      url: draft.missingUrl,
      headers: draft.missingHeaders,
    },
  };
}

/** Not read as stored values: no text of the registry may become a `keyring:` reference. */
function draftRows(values: Record<string, string>, secrets: readonly string[]): KeyValueRow[] {
  return Object.entries(values).map(([key, value]) => ({
    key,
    value,
    secret: secrets.includes(key),
  }));
}

/** The name, with a number when a server has it already (upper and lower case count as the same). */
function freeName(name: string, taken: readonly string[]): string {
  const used = new Set(taken.map((other) => other.toLowerCase()));
  let free = name;
  for (let number = 2; used.has(free.toLowerCase()); number++) free = `${name} (${number})`;
  return free;
}

/** One problem for each `<name>` that is still in one of the texts of a field. */
function openNames(
  missing: readonly McpRegistryMissingArg[],
  texts: readonly string[],
  field: { where: string; stored: string },
): string[] {
  return missing
    .filter(({ name }) => texts.some((text) => text.includes(`<${name}>`)))
    .map(({ name, secret }) =>
      secret
        ? `Replace <${name}> in ${field.where} with a {{variable}} of an environment that has a secret value: ${field.stored} stored in the database, not in the keyring.`
        : `Replace <${name}> in ${field.where} with a value.`,
    );
}

/** One problem for each named row that is still empty. */
function emptyRows(
  missing: readonly McpRegistryMissingEnv[],
  rows: readonly KeyValueRow[],
  kind: string,
): string[] {
  return missing
    .filter(({ name }) =>
      rows.some((row) => row.key.trim() === name && row.value.trim() === "" && !row.stored),
    )
    .map(
      ({ name, pattern }) => `${kind} ${name} needs a value${pattern ? ` like ${pattern}` : ""}.`,
    );
}

/** A TCP port from text, or `null` when empty or not a valid port. */
export function parsePort(text: string): number | null {
  const value = Number(text.trim());
  return Number.isInteger(value) && value >= 1 && value <= 65535 ? value : null;
}

/** The fields of the form that a problem can belong to. */
export type ProblemField =
  | "name"
  | "command"
  | "args"
  | "env"
  | "url"
  | "headers"
  | "azureCredentials"
  | "oauthCallbackPort"
  | "roots";

/** Returns human-readable problems; an empty list means the form can be submitted. */
export function validateForm(form: ServerFormState): string[] {
  return findProblems(form).map(({ message }) => message);
}

/** The problems of each field that has one, as one text. */
export function fieldErrors(form: ServerFormState): Partial<Record<ProblemField, string>> {
  const errors: Partial<Record<ProblemField, string>> = {};
  for (const { field, message } of findProblems(form)) {
    errors[field] = errors[field] ? `${errors[field]} ${message}` : message;
  }
  return errors;
}

function findProblems(form: ServerFormState): { field: ProblemField; message: string }[] {
  const problems: { field: ProblemField; message: string }[] = [];
  const add = (field: ProblemField, ...messages: string[]) =>
    problems.push(...messages.map((message) => ({ field, message })));
  if (form.name.trim() === "") add("name", "Name is required.");
  if (form.transport === "stdio") {
    if (form.command.trim() === "") add("command", "Command is required for stdio servers.");
    add(
      "args",
      ...openNames(form.missing.args, parseArgs(form.args), {
        where: "the arguments",
        stored: "arguments are",
      }),
    );
    add("env", ...emptyRows(form.missing.env, form.env, "Environment variable"));
  } else {
    const url = form.url.trim();
    const open = openNames(form.missing.url, [url], { where: "the URL", stored: "the URL is" });
    if (open.length > 0) add("url", ...open);
    else if (url === "") add("url", "URL is required for HTTP servers.");
    else if (!/^https?:\/\//i.test(url) || !URL.canParse(url)) {
      add("url", "URL must be a valid http:// or https:// address.");
    }
    const required = form.missing.headers.filter((header) => header.required);
    add("headers", ...emptyRows(required, form.headers, "Header"));
  }
  if (form.transport === "http" && form.oauth && form.azureCredentials) {
    add("azureCredentials", "OAuth sign-in and the Azure login cannot be combined.");
  }
  if (form.transport === "http" && form.oauth) {
    const port = form.oauthCallbackPort.trim();
    if (port !== "" && parsePort(port) === null) {
      add("oauthCallbackPort", "The callback port must be a number between 1 and 65535.");
    }
  }
  for (const root of parseRoots(form.roots)) {
    if (!isRoot(root)) {
      add("roots", `Root "${root}" must be an absolute folder path or a file:// address.`);
    }
  }
  return problems;
}
