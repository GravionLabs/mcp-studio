// The sample data of the demo build. Everything is fixed: no randomness and no reading of the clock,
// so two runs render the same.

import type {
  CollectionTree,
  Environment,
  Flow,
  FlowRun,
  HistoryEntry,
  MessageRecord,
  Price,
  PromptInfo,
  ResourceInfo,
  ResourceTemplateInfo,
  ServerDefinition,
  Span,
  TestSuite,
  ToolInfo,
} from "../app/core/bindings";

/** The fixed "now" of the demo (2026-01-15 09:30 UTC). */
export const DEMO_NOW = Date.UTC(2026, 0, 15, 9, 30, 0);

const DAY = 86_400_000;

/** The server that is connected when the demo starts. */
export const WEATHER = "demo-weather";
export const FILES = "demo-files";
export const ISSUES = "demo-issues";

/** Its recorded session: the inspector and the traces show it. */
export const SESSION = "demo-session-1";

function server(
  id: string,
  name: string,
  input: Partial<ServerDefinition> & Pick<ServerDefinition, "transport" | "tags">,
): ServerDefinition {
  return {
    id,
    name,
    createdAt: DEMO_NOW - 30 * DAY,
    updatedAt: DEMO_NOW - DAY,
    command: null,
    args: [],
    env: {},
    cwd: null,
    url: null,
    headers: {},
    ...input,
  };
}

/** Sorted by name, like the registry of the app. */
export const SERVERS: ServerDefinition[] = [
  server(FILES, "Filesystem", {
    transport: "stdio",
    command: "npx",
    args: ["-y", "@modelcontextprotocol/server-filesystem", "/home/demo/projects"],
    tags: ["local"],
    roots: ["/home/demo/projects"],
  }),
  server(ISSUES, "Issue tracker", {
    transport: "http",
    url: "https://issues.example.com/mcp",
    headers: { Authorization: "Bearer {{issueToken}}" },
    tags: ["team"],
  }),
  server(WEATHER, "Weather", {
    transport: "http",
    url: "https://weather.example.com/mcp",
    tags: ["team", "sample"],
  }),
];

const city = { type: "string", description: "Name of the city, for example Zurich" };

export const TOOLS: Record<string, ToolInfo[]> = {
  [WEATHER]: [
    {
      name: "get_forecast",
      title: "Get forecast",
      description: "Returns the weather forecast of a city for the next days.",
      inputSchema: {
        type: "object",
        properties: {
          city: { ...city, default: "Zurich" },
          days: { type: "integer", description: "How many days, 1 to 7", default: 3 },
        },
        required: ["city"],
      },
    },
    {
      name: "get_alerts",
      title: "Get alerts",
      description: "Lists the active weather warnings of a region.",
      inputSchema: {
        type: "object",
        properties: { region: { type: "string", description: "Region code" } },
        required: ["region"],
      },
    },
    {
      name: "convert",
      description: "Converts.",
      inputSchema: {
        type: "object",
        properties: { value: { type: "number" }, unit: { type: "string" } },
      },
    },
  ],
  [FILES]: [
    {
      name: "read_file",
      description: "Reads a text file below the allowed folders.",
      inputSchema: {
        type: "object",
        properties: { path: { type: "string", description: "Path of the file" } },
        required: ["path"],
      },
    },
  ],
  [ISSUES]: [
    {
      name: "search_issues",
      description: "Searches the issues of a project by text.",
      ui: { resourceUri: "ui://issues/results", visibility: ["model", "app"] },
      inputSchema: {
        type: "object",
        properties: { query: { type: "string", description: "Words to search for" } },
        required: ["query"],
      },
    },
  ],
};

export const RESOURCES: Record<string, ResourceInfo[]> = {
  [WEATHER]: [
    {
      uri: "weather://stations",
      name: "stations",
      description: "The weather stations the server reads",
      mimeType: "application/json",
    },
  ],
};

export const RESOURCE_TEMPLATES: Record<string, ResourceTemplateInfo[]> = {
  [WEATHER]: [
    {
      uriTemplate: "weather://cities/{city}",
      name: "city",
      description: "Current conditions of a city",
    },
  ],
};

export const PROMPTS: Record<string, PromptInfo[]> = {
  [WEATHER]: [
    {
      name: "plan_trip",
      description: "Plans a day trip around the forecast",
      arguments: [{ name: "city", description: "Where to go", required: true }],
    },
  ],
};

export const CITIES = ["Basel", "Bern", "Geneva", "Zurich"];

/** The `CallToolResult` of `get_forecast`. */
export function forecast(cityName: string): Record<string, unknown> {
  const structured = {
    city: cityName,
    days: [
      { date: "2026-01-15", high: 4, low: -2, condition: "snow" },
      { date: "2026-01-16", high: 6, low: 0, condition: "cloudy" },
      { date: "2026-01-17", high: 8, low: 1, condition: "sunny" },
    ],
  };
  return {
    content: [{ type: "text", text: JSON.stringify(structured) }],
    structuredContent: structured,
    isError: false,
  };
}

export const ENVIRONMENTS: Environment[] = [
  { id: "demo-env-local", name: "Local", variables: { issueToken: "local-sample-token" } },
  {
    id: "demo-env-staging",
    name: "Staging",
    variables: { issueToken: "keyring:staging-issue-token" },
  },
];

export const COLLECTIONS: CollectionTree = {
  collections: [{ id: "demo-collection", parentId: null, name: "Smoke tests", sortOrder: 0 }],
  requests: [
    {
      id: "demo-request-1",
      collectionId: "demo-collection",
      serverId: WEATHER,
      method: "tools/call",
      name: "Forecast Zurich",
      toolName: "get_forecast",
      arguments: { city: "Zurich", days: 3 },
      notes: "",
      sortOrder: 0,
      updatedAt: DEMO_NOW - DAY,
    },
  ],
};

/** Newest first. */
export const HISTORY: HistoryEntry[] = [
  {
    id: 2,
    serverId: WEATHER,
    method: "tools/call",
    target: "get_alerts",
    arguments: { region: "XX" },
    isError: true,
    cancelled: false,
    durationMs: 95,
    result: { content: [{ type: "text", text: "unknown region XX" }], isError: true },
    error: "unknown region XX",
    ts: DEMO_NOW - 60_000,
  },
  {
    id: 1,
    serverId: WEATHER,
    method: "tools/call",
    target: "get_forecast",
    arguments: { city: "Zurich", days: 3 },
    isError: false,
    cancelled: false,
    durationMs: 240,
    result: forecast("Zurich"),
    error: null,
    ts: DEMO_NOW - 120_000,
  },
];

const START = DEMO_NOW - 180_000;

function message(
  id: number,
  offset: number,
  direction: MessageRecord["direction"],
  jsonrpcId: string | null,
  body: Record<string, unknown>,
  extra: Partial<MessageRecord> = {},
): MessageRecord {
  const payload = JSON.stringify({
    jsonrpc: "2.0",
    ...(jsonrpcId === null ? {} : { id: Number(jsonrpcId) }),
    ...body,
  });
  return {
    id,
    sessionId: SESSION,
    serverId: WEATHER,
    direction,
    jsonrpcId,
    method: typeof body["method"] === "string" ? body["method"] : null,
    payload,
    bytes: payload.length,
    isError: false,
    ts: START + offset,
    durationMs: null,
    tokens: null,
    tokenSource: null,
    spanId: "demo-span-session",
    mark: null,
    ...extra,
  };
}

const estimate = (tokens: number) => ({ tokens, tokenSource: "estimate" as const });

export const MESSAGES: MessageRecord[] = [
  message(1, 0, "out", "1", {
    method: "initialize",
    params: { protocolVersion: "2025-11-25", clientInfo: { name: "mcp-studio" } },
  }),
  message(
    2,
    85,
    "in",
    "1",
    { result: { protocolVersion: "2025-11-25", serverInfo: { name: "weather" } } },
    { durationMs: 85 },
  ),
  message(3, 90, "out", null, { method: "notifications/initialized" }),
  message(4, 120, "out", "2", { method: "tools/list" }),
  message(
    5,
    160,
    "in",
    "2",
    { result: { tools: TOOLS[WEATHER] } },
    { durationMs: 40, ...estimate(212) },
  ),
  message(
    6,
    60_000,
    "out",
    "3",
    {
      method: "tools/call",
      params: { name: "get_forecast", arguments: { city: "Zurich", days: 3 } },
    },
    { spanId: "demo-span-forecast", ...estimate(14) },
  ),
  message(
    7,
    60_240,
    "in",
    "3",
    { result: forecast("Zurich") },
    { durationMs: 240, spanId: "demo-span-forecast", ...estimate(118) },
  ),
  message(
    8,
    120_000,
    "out",
    "4",
    { method: "tools/call", params: { name: "get_alerts", arguments: { region: "XX" } } },
    { spanId: "demo-span-alerts", ...estimate(11) },
  ),
  message(
    9,
    120_095,
    "in",
    "4",
    { result: { content: [{ type: "text", text: "unknown region XX" }], isError: true } },
    { durationMs: 95, isError: true, spanId: "demo-span-alerts", ...estimate(9) },
  ),
];

function span(
  id: string,
  kind: Span["kind"],
  name: string,
  offset: number,
  duration: number,
  extra: Partial<Span> = {},
): Span {
  return {
    id,
    traceId: SESSION,
    parentId: "demo-span-session",
    kind,
    name,
    startedAt: START + offset,
    endedAt: START + offset + duration,
    status: "ok",
    attributes: { serverId: WEATHER, sessionId: SESSION },
    tokens: null,
    ...extra,
  };
}

/** Ordered by start time. */
export const SPANS: Span[] = [
  span("demo-span-session", "session", "Weather", 0, 150_000, { parentId: null, tokens: 364 }),
  span("demo-span-forecast", "tool", "get_forecast", 60_000, 240, {
    attributes: { tool: "get_forecast", jsonrpcId: "3" },
    tokens: 132,
  }),
  span("demo-span-alerts", "tool", "get_alerts", 120_000, 95, {
    attributes: { tool: "get_alerts", jsonrpcId: "4" },
    status: "error",
    tokens: 20,
  }),
];

export const PRICES: Price[] = [
  {
    model: "example-large",
    inputPerMtok: 3,
    outputPerMtok: 15,
    cacheReadPerMtok: 0.3,
    cacheWritePerMtok: null,
    currency: "USD",
  },
  {
    model: "example-small",
    inputPerMtok: 0.25,
    outputPerMtok: 1.25,
    cacheReadPerMtok: null,
    cacheWritePerMtok: null,
    currency: "USD",
  },
];

export const FLOW: Flow = {
  version: 1,
  name: "Morning briefing",
  steps: [
    { id: "input", type: "input", inputs: { city: { type: "string" } } },
    {
      id: "forecast",
      type: "tool",
      server: "Weather",
      tool: "get_forecast",
      arguments: { city: "{{inputs.city}}" },
    },
    {
      id: "summary",
      type: "llm",
      model: "ollama:llama3.1:8b",
      prompt: "Summarize this forecast: {{steps.forecast.output}}",
    },
    { id: "result", type: "output", outputs: { text: "{{steps.summary.output}}" } },
  ],
};

export const FLOW_ID = "demo-flow";

export const FLOW_YAML = `version: 1
name: Morning briefing
steps:
  - id: input
    type: input
    inputs:
      city: { type: string }
  - id: forecast
    type: tool
    server: Weather
    tool: get_forecast
    arguments:
      city: "{{inputs.city}}"
  - id: summary
    type: llm
    model: ollama:llama3.1:8b
    prompt: "Summarize this forecast: {{steps.forecast.output}}"
  - id: result
    type: output
    outputs:
      text: "{{steps.summary.output}}"
`;

const RUN_START = DEMO_NOW - 3_600_000;
const SUMMARY = "Snow today, then milder and sunny by Saturday.";

export const RUN: FlowRun = {
  id: "demo-run",
  flowId: FLOW_ID,
  flow: FLOW,
  inputs: { city: "Zurich" },
  status: "succeeded",
  startedAt: RUN_START,
  endedAt: RUN_START + 1_450,
  outputs: { text: SUMMARY },
  error: null,
  replayOf: null,
  steps: FLOW.steps.map((step, seq) => ({
    seq,
    stepId: step.id,
    kind: step.type,
    status: "succeeded",
    startedAt: RUN_START + seq * 300,
    endedAt: RUN_START + seq * 300 + 250,
    resolved: null,
    output: step.type === "llm" || step.type === "output" ? SUMMARY : null,
    error: null,
    spanId: null,
  })),
  calls: [
    {
      seq: 0,
      stepId: "forecast",
      server: "Weather",
      tool: "get_forecast",
      arguments: { city: "Zurich" },
      result: forecast("Zurich"),
      isError: false,
      denied: false,
    },
  ],
};

export const SUITES: TestSuite[] = [
  {
    id: "demo-suite",
    serverId: WEATHER,
    name: "Tool choice",
    systemPrompt: "You help plan trips.",
    cases: [
      {
        id: "demo-case-1",
        input: "Will it snow in Bern tomorrow?",
        expectation: { kind: "tool", name: "get_forecast" },
        notes: null,
      },
      {
        id: "demo-case-2",
        input: "Say hello.",
        expectation: { kind: "noTool" },
        notes: null,
      },
    ],
    updatedAt: DEMO_NOW - DAY,
  },
];
