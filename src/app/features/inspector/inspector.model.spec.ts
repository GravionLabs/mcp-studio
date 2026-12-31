import { describe, expect, it } from "vitest";
import type { MessageRecord, SessionSummary } from "../../core/bindings";
import {
  NO_FILTER,
  describeResponseCheck,
  detailActions,
  isServerless,
  matchMark,
  sessionActions,
  sessionSource,
  mayBeToolResult,
  outputMark,
  formatBytes,
  formatClock,
  formatTokens,
  tokenSourceHint,
  labelFor,
  maskedLines,
  describeRules,
  sessionFileTitle,
  sessionLabel,
  matchesFilter,
  neighbourMessage,
  prettyPayload,
} from "./inspector.model";

const message = (overrides: Partial<MessageRecord> = {}) => ({
  id: 1,
  sessionId: "sess",
  serverId: "srv",
  direction: "out" as const,
  jsonrpcId: "1",
  method: "tools/call" as string | null,
  payload: '{"id":1,"method":"tools/call","params":{"name":"echo"}}',
  bytes: 55,
  isError: false,
  ts: 0,
  durationMs: null,
  tokens: null,
  tokenSource: null,
  spanId: null,
  mark: null,
  ...overrides,
});

describe("matchesFilter", () => {
  it("accepts everything without a filter", () => {
    expect(matchesFilter(message(), NO_FILTER)).toBe(true);
  });

  it("filters by server, direction, errors, and text", () => {
    expect(matchesFilter(message({ serverId: "a" }), { ...NO_FILTER, serverId: "b" })).toBe(false);
    expect(matchesFilter(message({ serverId: "a" }), { ...NO_FILTER, serverId: "a" })).toBe(true);
    expect(matchesFilter(message(), { ...NO_FILTER, direction: "in" })).toBe(false);
    expect(matchesFilter(message(), { ...NO_FILTER, errorsOnly: true })).toBe(false);
    expect(matchesFilter(message({ isError: true }), { ...NO_FILTER, errorsOnly: true })).toBe(
      true,
    );
    expect(matchesFilter(message(), { ...NO_FILTER, search: "ECHO" })).toBe(true);
    expect(matchesFilter(message(), { ...NO_FILTER, search: "nothing" })).toBe(false);
  });

  it("matches responses through their request's method", () => {
    const response = message({ method: null, direction: "in" });
    const lookup = () => "tools/call";
    expect(matchesFilter(response, { ...NO_FILTER, method: "tools/call" }, lookup)).toBe(true);
    expect(matchesFilter(response, { ...NO_FILTER, method: "tools/list" }, lookup)).toBe(false);
    expect(matchesFilter(response, { ...NO_FILTER, method: "tools/call" })).toBe(false);
  });
});

describe("labelFor", () => {
  it("names requests with their target", () => {
    expect(labelFor(message())).toEqual({ text: "tools/call · echo", kind: "request" });
  });

  it("marks notifications, results, and errors", () => {
    expect(
      labelFor(message({ jsonrpcId: null, method: "notifications/initialized", payload: "{}" })),
    ).toEqual({
      text: "notifications/initialized",
      kind: "notification",
    });
    expect(labelFor(message({ method: null, payload: "{}" }), "tools/list")).toEqual({
      text: "result · tools/list",
      kind: "response",
    });
    expect(labelFor(message({ method: null, isError: true, payload: "{}" }))).toEqual({
      text: "error",
      kind: "error",
    });
  });

  it("survives payloads that are not JSON", () => {
    expect(labelFor(message({ payload: "garbage" })).text).toBe("tools/call");
  });
});

describe("formatting", () => {
  it("formats the clock with milliseconds", () => {
    const ts = new Date(2026, 0, 1, 9, 5, 7, 42).getTime();
    expect(formatClock(ts)).toBe("09:05:07.042");
  });

  it("formats sizes", () => {
    expect(formatBytes(12)).toBe("12 B");
    expect(formatBytes(2048)).toBe("2.0 KiB");
    expect(formatBytes(3 * 1024 * 1024)).toBe("3.0 MiB");
  });

  it("pretty-prints JSON and keeps other text", () => {
    expect(prettyPayload('{"a":1}')).toBe('{\n  "a": 1\n}');
    expect(prettyPayload("nope")).toBe("nope");
  });
});

describe("formatTokens", () => {
  it("marks estimates with a tilde", () => {
    expect(formatTokens(42, "estimate")).toBe("~42 tokens");
    expect(formatTokens(0, "estimate")).toBe("~0 tokens");
  });

  it("shortens large counts", () => {
    expect(formatTokens(1234, "estimate")).toBe("~1.2k tokens");
  });

  it("shows exact counts without a tilde", () => {
    expect(formatTokens(1234, "exact")).toBe("1.2k tokens");
    expect(formatTokens(7, "exact")).toBe("7 tokens");
  });

  it("explains the source", () => {
    expect(tokenSourceHint("estimate")).toContain("Estimated");
    expect(tokenSourceHint("exact")).toContain("Exact");
  });
});

describe("session export", () => {
  const session = { id: "s", origin: "studio", startedAt: 0, endedAt: null, messages: 1 };

  it("labels an open and an ended session", () => {
    expect(sessionLabel(session)).toContain("still open · from the app · 1 message");
    const ended = sessionLabel({ ...session, origin: "proxy", endedAt: 1000, messages: 2 });
    expect(ended).toContain("through the proxy · 2 messages");
    expect(ended).not.toContain("still open");
  });

  it("lists only the kinds that were masked", () => {
    expect(maskedLines({ secrets: 0, headers: 0, bearerTokens: 0, namedValues: 0 })).toEqual([]);
    expect(maskedLines({ secrets: 2, headers: 0, bearerTokens: 1, namedValues: 0 })).toEqual([
      "2 values of server secrets",
      "1 bearer token",
    ]);
  });

  it("names the file after the server and the day", () => {
    expect(sessionFileTitle("Weather", session)).toBe("Weather session 1970-01-01");
  });
});

describe("output schema checks", () => {
  const violations = {
    status: "violations" as const,
    violations: [{ pointer: "/total", message: '"five" is not of type "integer"' }],
  };

  it("marks a violating response with a text and lists the violations", () => {
    expect(outputMark(violations)).toBe("invalid output");
    expect(describeResponseCheck(violations)).toEqual({
      valid: false,
      text: "Output schema: 1 violation",
      violations: [{ path: "/total", message: '"five" is not of type "integer"' }],
    });
  });

  it("has no mark and says that the schema is unknown without a recorded one", () => {
    const check = { status: "unknownSchema" as const };
    expect(outputMark(check)).toBeNull();
    expect(describeResponseCheck(check)?.text).toMatch(/^Output schema: unknown/);
  });

  it("has no mark for a valid, unchecked or not yet checked response", () => {
    for (const check of [
      { status: "valid" as const },
      { status: "notChecked" as const },
      undefined,
    ]) {
      expect(outputMark(check)).toBeNull();
    }
    expect(describeResponseCheck({ status: "notChecked" })).toBeNull();
    expect(describeResponseCheck(undefined)).toBeNull();
  });

  it("asks only for successful responses", () => {
    const response = { ...message({ method: null, direction: "in" }), tokens: null };
    const record = { ...response, tokenSource: null, spanId: null };
    expect(mayBeToolResult(record)).toBe(true);
    expect(mayBeToolResult({ ...record, isError: true })).toBe(false);
    expect(mayBeToolResult({ ...record, method: "tools/call" })).toBe(false);
    expect(mayBeToolResult({ ...record, jsonrpcId: null })).toBe(false);
  });
});

describe("an imported session", () => {
  const session: SessionSummary = {
    id: "i",
    origin: "imported",
    startedAt: 0,
    endedAt: 1000,
    messages: 1,
    serverName: "<b>Weather</b>",
    fileName: "<i>given</i>.json",
  };
  const record: MessageRecord = {
    ...message({ sessionId: "i", serverId: "" }),
    tokens: 3,
    tokenSource: "estimate",
    spanId: null,
  };

  it("is marked with the names of the file and of the server, as they are", () => {
    expect(sessionSource(session)).toBe("imported from <i>given</i>.json · server <b>Weather</b>");
    expect(sessionLabel(session)).toContain(" · imported · 1 message");
  });

  it("offers for a message what a recorded one offers, and nothing that needs a server", () => {
    expect(detailActions(record)).toEqual(["countExactly", "copy"]);
    expect(detailActions({ ...record, serverId: "srv" })).toEqual(detailActions(record));
    expect(detailActions({ ...record, tokenSource: "exact" })).toEqual(["copy"]);
    expect(detailActions({ ...record, tokens: null })).toEqual(["copy"]);
  });

  it("can be shown alone", () => {
    const filter = { ...NO_FILTER, sessionId: "i" };
    expect(matchesFilter(record, filter)).toBe(true);
    expect(matchesFilter({ ...record, sessionId: "other" }, filter)).toBe(false);
  });
});

describe("sessions of a mock", () => {
  const session = (origin: string): SessionSummary => ({
    id: "s",
    origin,
    startedAt: 0,
    endedAt: 1000,
    messages: 2,
    serverName: "Shop",
    fileName: null,
  });

  it("are named after the mock", () => {
    expect(sessionSource(session("mock"))).toBe("mock Shop");
    expect(sessionSource(session("proxy"))).toBe("Shop");
    expect(sessionLabel(session("mock"))).toContain("answered by a mock · 2 messages");
  });

  it("belong to no server, as the imported ones", () => {
    const serverless = ["studio", "proxy", "imported", "mock"].filter((origin) =>
      isServerless(session(origin)),
    );
    expect(serverless).toEqual(["imported", "mock"]);
  });

  it("can only be opened, not made into a new mock or removed", () => {
    expect(sessionActions(session("mock"))).toEqual(["open"]);
    expect(sessionActions(session("proxy"))).toEqual(["open", "createMock"]);
    expect(sessionActions(session("imported"))).toEqual(["open", "createMock", "remove"]);
  });

  it("offer nothing that needs a server for a message", () => {
    const request = message({ serverId: "", mark: "noMatch", tokens: 3, tokenSource: "estimate" });
    expect(detailActions(request)).toEqual(["countExactly", "copy"]);
  });

  it("mark only the requests without a recorded response", () => {
    expect(matchMark(message({ serverId: "", mark: "noMatch" }))?.text).toBe("no match");
    expect(matchMark(message({ serverId: "" }))).toBeNull();
  });

  it("say when the fallback answered a request without a match", () => {
    const mark = matchMark(message({ serverId: "", mark: "noMatchFallback" }));
    expect(mark?.text).toBe("no match, fallback");
    expect(mark?.hint).toContain("the fallback answered");
  });
});

describe("own masking rules", () => {
  const rules = { patterns: ["acme", "(", ""], paths: ["/a"] };
  const preview = {
    masked: { secrets: 0, headers: 0, bearerTokens: 0, namedValues: 0 },
    messages: 1,
    lastMessageId: 1,
    open: false,
    patterns: [
      { hits: 2, error: null },
      { hits: 0, error: "unclosed group" },
      { hits: 0, error: null },
    ],
    paths: [{ hits: 1, error: null }],
    sample: '{"a": "masked"}',
  };

  it("shows the hits per pattern and path and a masked message", () => {
    expect(describeRules(rules, preview)).toEqual({
      patterns: [
        { value: "acme", hits: "2 hits", error: "" },
        { value: "(", hits: "", error: "unclosed group" },
        { value: "", hits: "", error: "" },
      ],
      paths: [{ value: "/a", hits: "1 hit", error: "" }],
      sample: '{"a": "masked"}',
      blocked: true,
    });
  });

  it("has no hits without a preview, and nothing blocks", () => {
    const shown = describeRules(rules, null);

    expect(shown.patterns.map((row) => row.hits)).toEqual(["", "", ""]);
    expect(shown.sample).toBe("");
    expect(shown.blocked).toBe(false);
  });
});

describe("neighbourMessage", () => {
  const list = [message({ id: 3 }), message({ id: 5 }), message({ id: 9 })];
  const next = (selected: number | null, step: 1 | -1) =>
    neighbourMessage(list, selected, step)?.id ?? null;

  it("steps through the list as it is", () => {
    expect([next(3, 1), next(5, 1), next(9, -1), next(5, -1)]).toEqual([5, 9, 5, 3]);
  });

  it("gives nothing beyond the ends", () => {
    expect([next(9, 1), next(3, -1)]).toEqual([null, null]);
  });

  it("starts at the first or the last one without a selection in the list", () => {
    expect([next(null, 1), next(null, -1), next(4, 1), next(4, -1)]).toEqual([3, 9, 3, 9]);
  });

  it("gives nothing from an empty list", () => {
    expect(neighbourMessage([], null, 1)).toBeNull();
    expect(neighbourMessage([], 3, -1)).toBeNull();
  });
});
