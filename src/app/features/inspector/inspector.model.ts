import type {
  MaskedCounts,
  MessageRecord,
  ResponseCheck,
  SessionSummary,
  MaskingRules,
  RuleCheck,
  SessionExportPreview,
} from "../../core/bindings";
import { describeOutputCheck, type OutputCheckSummary } from "../results/result.model";

export interface MessageFilterState {
  /** Only the messages of this session; empty for all of them. */
  sessionId: string;
  serverId: string;
  method: string;
  direction: "" | "out" | "in";
  errorsOnly: boolean;
  search: string;
}

export const NO_FILTER: MessageFilterState = {
  sessionId: "",
  serverId: "",
  method: "",
  direction: "",
  errorsOnly: false,
  search: "",
};

/** Whether a message that just arrived belongs in the list for the given filter. */
export function matchesFilter(
  message: MessageRecord,
  filter: MessageFilterState,
  requestMethodOf: (jsonrpcId: string | null, sessionId: string) => string | undefined = () =>
    undefined,
): boolean {
  if (filter.sessionId && message.sessionId !== filter.sessionId) return false;
  if (filter.serverId && message.serverId !== filter.serverId) return false;
  if (filter.direction && message.direction !== filter.direction) return false;
  if (filter.errorsOnly && !message.isError) return false;
  if (filter.method) {
    const method = message.method ?? requestMethodOf(message.jsonrpcId, message.sessionId);
    if (method !== filter.method) return false;
  }
  if (filter.search && !message.payload.toLowerCase().includes(filter.search.toLowerCase())) {
    return false;
  }
  return true;
}

/**
 * The message before (`-1`) or after (`1`) the selected one. Without a selection in the list, the
 * first or the last one; null at the end of the list and in an empty one.
 */
export function neighbourMessage(
  messages: readonly MessageRecord[],
  selectedId: number | null,
  step: 1 | -1,
): MessageRecord | null {
  const at = messages.findIndex((message) => message.id === selectedId);
  if (at === -1) return (step === 1 ? messages[0] : messages.at(-1)) ?? null;
  return messages[at + step] ?? null;
}

/** An action of the detail of a message. None of them sends anything to an MCP server. */
export type DetailAction = "copy" | "countExactly";

/**
 * What the detail offers for a message. One of an imported session or of a mock belongs to no server,
 * so an action that needs one, such as sending it again or subscribing, must not be added without looking at that.
 */
export function detailActions(message: MessageRecord): DetailAction[] {
  return message.tokens !== null && message.tokenSource !== "exact"
    ? ["countExactly", "copy"]
    : ["copy"];
}

/** Whether the session belongs to no registered server: it is imported, or one of a mock. */
export function isServerless(session: SessionSummary): boolean {
  return session.origin === "imported" || session.origin === "mock";
}

/** What a session belongs to: its server, its mock, or the file it was imported from. */
export function sessionSource(session: SessionSummary): string {
  if (session.origin === "imported") {
    return `imported from ${session.fileName ?? ""} · server ${session.serverName}`;
  }
  return session.origin === "mock" ? `mock ${session.serverName}` : session.serverName;
}

/** An action of the list of sessions. */
export type SessionAction = "open" | "createMock" | "remove";

/**
 * What the list offers for a session. One of a mock holds only what the mock has already, so no new
 * mock is made of it; it goes with its mock.
 */
export function sessionActions(session: SessionSummary): SessionAction[] {
  if (session.origin === "mock") return ["open"];
  return session.origin === "imported" ? ["open", "createMock", "remove"] : ["open", "createMock"];
}

/** What marks a request the mock had no recorded response for, and what it got instead. */
export function matchMark(message: MessageRecord): { text: string; hint: string } | null {
  switch (message.mark) {
    case null:
      return null;
    case "noMatch":
      return { text: "no match", hint: "the mock holds no recorded response for this request" };
    case "noMatchFallback":
      return {
        text: "no match, fallback",
        hint:
          "the mock holds no recorded response for this request; the fallback answered with the " +
          "first one of the same tool, resource or prompt",
      };
  }
}

/**
 * Whether the message can be a successful `tools/call` response. The backend finds its request, which
 * may not be loaded and may share its id with a request from the other side.
 */
export function mayBeToolResult(message: MessageRecord): boolean {
  return message.method === null && message.jsonrpcId !== null && !message.isError;
}

/** The text that marks the row of a response that breaks its `outputSchema`. */
export function outputMark(check: ResponseCheck | undefined): string | null {
  return check?.status === "violations" ? "invalid output" : null;
}

/** What the detail says about the `outputSchema` of a response; `null` says nothing. */
export function describeResponseCheck(check: ResponseCheck | undefined): OutputCheckSummary | null {
  if (!check) return null;
  if (check.status === "unknownSchema") {
    return {
      valid: true,
      text: "Output schema: unknown, no recorded tools/list names this tool",
      violations: [],
    };
  }
  return describeOutputCheck(check);
}

/** `HH:MM:SS.mmm` in local time. */
export function formatClock(ts: number): string {
  const d = new Date(ts);
  const p = (n: number, width = 2) => String(n).padStart(width, "0");
  return `${p(d.getHours())}:${p(d.getMinutes())}:${p(d.getSeconds())}.${p(d.getMilliseconds(), 3)}`;
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

/** Token count for display. Estimates are prefixed with `~` so they are never mistaken for exact. */
export function formatTokens(tokens: number, source: "estimate" | "exact" | null): string {
  const text = tokens < 1000 ? String(tokens) : `${(tokens / 1000).toFixed(1)}k`;
  return `${source === "exact" ? "" : "~"}${text} tokens`;
}

/** Explains where a token count comes from, for tooltips. */
export function tokenSourceHint(source: "estimate" | "exact" | null): string {
  return source === "exact"
    ? "Exact count reported by the provider"
    : "Estimated offline, not an exact count";
}

export interface RowLabel {
  /** Short text for the timeline row. */
  text: string;
  kind: "request" | "response" | "notification" | "error";
}

/** Describes a message for the list: method for requests, `result`/`error` for responses. */
export function labelFor(message: MessageRecord, requestMethod?: string): RowLabel {
  let payload: Record<string, unknown> = {};
  try {
    const parsed: unknown = JSON.parse(message.payload);
    if (typeof parsed === "object" && parsed !== null) payload = parsed as Record<string, unknown>;
  } catch {
    // shown as-is below
  }
  if (message.method) {
    const detail =
      typeof payload["params"] === "object" && payload["params"] !== null
        ? nameOf(payload["params"] as Record<string, unknown>)
        : "";
    const text = detail ? `${message.method} · ${detail}` : message.method;
    return { text, kind: message.jsonrpcId === null ? "notification" : "request" };
  }
  const via = requestMethod ? ` · ${requestMethod}` : "";
  return message.isError
    ? { text: `error${via}`, kind: "error" }
    : { text: `result${via}`, kind: "response" };
}

function nameOf(params: Record<string, unknown>): string {
  for (const key of ["name", "uri"]) {
    const value = params[key];
    if (typeof value === "string") return value;
  }
  return "";
}

/** Pretty-printed payload, or the raw text if it is not JSON. */
export function prettyPayload(payload: string): string {
  try {
    return JSON.stringify(JSON.parse(payload), null, 2);
  } catch {
    return payload;
  }
}

/** One session in the export dialog. */
export function sessionLabel(session: SessionSummary): string {
  const start = new Date(session.startedAt).toLocaleString();
  const end =
    session.endedAt === null ? "still open" : new Date(session.endedAt).toLocaleTimeString();
  const count = `${session.messages} ${session.messages === 1 ? "message" : "messages"}`;
  const origins: Record<string, string> = {
    proxy: "through the proxy",
    imported: "imported",
    mock: "answered by a mock",
  };
  const origin = origins[session.origin] ?? "from the app";
  return `${start} – ${end} · ${origin} · ${count}`;
}

/** What was masked, one line per kind that occurred. */
export function maskedLines(masked: MaskedCounts): string[] {
  const kinds: [number, string, string][] = [
    [masked.secrets, "value of a server secret", "values of server secrets"],
    [
      masked.headers,
      "Authorization, Cookie or API key header",
      "Authorization, Cookie or API key headers",
    ],
    [masked.bearerTokens, "bearer token", "bearer tokens"],
    [masked.namedValues, "value under a secret name", "values under secret names"],
  ];
  return kinds
    .filter(([count]) => count > 0)
    .map(([count, one, many]) => `${count} ${count === 1 ? one : many}`);
}

/** A pattern or path of the export dialog with what the preview says about it. */
export interface RuleRow {
  value: string;
  /** Empty without a preview, for an empty field and for a rule that cannot be used. */
  hits: string;
  error: string;
}

export function ruleRows(values: string[], checks: RuleCheck[] | undefined): RuleRow[] {
  return values.map((value, index) => {
    const check = value ? checks?.[index] : undefined;
    const error = check?.error ?? "";
    const hits = check && !error ? `${check.hits} ${check.hits === 1 ? "hit" : "hits"}` : "";
    return { value, hits, error };
  });
}

/** What the export dialog shows of the own rules, and whether they allow the export. */
export function describeRules(rules: MaskingRules, preview: SessionExportPreview | null) {
  const patterns = ruleRows(rules.patterns, preview?.patterns);
  const paths = ruleRows(rules.paths, preview?.paths);
  return {
    patterns,
    paths,
    sample: preview?.sample ?? "",
    blocked: [...patterns, ...paths].some((row) => row.error !== ""),
  };
}

/** The proposed name of the file of a session, without the extension. */
export function sessionFileTitle(serverName: string, session: SessionSummary): string {
  const day = new Date(session.startedAt).toISOString().slice(0, 10);
  return `${serverName} session ${day}`;
}
