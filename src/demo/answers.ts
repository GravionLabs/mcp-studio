// The answers of the demo backend: every command a view calls to show itself, plus connecting and
// calling a tool. Commands that would change stored data or leave the machine have no answer on
// purpose; calling one is recorded like any unanswered command. `baseline_save` is the exception: it
// answers without writing anything, so that the baseline page runs.

import type {
  Baseline,
  BaselineComparison,
  CallOffer,
  Change,
  ContextCost,
  Cost,
  HistoryFilter,
  LintReport,
  MessageFilter,
  SessionSummary,
  SessionUsage,
  SpanFilter,
  ToolCallRequest,
  ToolInfo,
} from "../app/core/bindings";
import { matchesFilter } from "../app/features/inspector/inspector.model";
import type { Answers, Args } from "./demo-backend";
import { DemoBackend } from "./demo-backend";
import {
  CITIES,
  COLLECTIONS,
  DEMO_NOW,
  ENVIRONMENTS,
  FLOW,
  FLOW_ID,
  FLOW_YAML,
  HISTORY,
  MESSAGES,
  PRICES,
  PROMPTS,
  RESOURCES,
  RESOURCE_TEMPLATES,
  RUN,
  SERVERS,
  SPANS,
  SUITES,
  TOOLS,
  WEATHER,
  forecast,
} from "./data";

function text(args: Args, key: string): string {
  const value = args[key];
  return typeof value === "string" ? value : "";
}

function serverById(id: string) {
  const server = SERVERS.find((s) => s.id === id);
  if (!server) throw new Error(`unknown server ${id}`);
  return server;
}

/** Rough and deterministic, like the offline estimate of the app. */
const tokensOf = (value: unknown) => Math.ceil(JSON.stringify(value).length / 4);

function priced(tokens: number, model: unknown): Cost | null {
  const price = PRICES.find((p) => p.model === model);
  if (!price) return null;
  return { amount: (tokens * (price.inputPerMtok ?? 0)) / 1_000_000, currency: price.currency };
}

function queryMessages(filter: Partial<MessageFilter>) {
  const state = {
    sessionId: filter.sessionId ?? "",
    serverId: filter.serverId ?? "",
    method: filter.method ?? "",
    direction: filter.direction ?? ("" as const),
    errorsOnly: filter.errorsOnly ?? false,
    search: filter.search ?? "",
  };
  const methodOf = (id: string | null, session: string) =>
    MESSAGES.find((m) => m.sessionId === session && m.jsonrpcId === id && m.method)?.method ??
    undefined;
  return MESSAGES.filter((m) => matchesFilter(m, state, methodOf)).slice(-(filter.limit ?? 500));
}

/** Without a server, the sessions of all of them. The demo has no session without a server. */
function sessionsOf(serverId: unknown): SessionSummary[] {
  const messages = MESSAGES.filter((m) => !serverId || m.serverId === serverId);
  return [...new Set(messages.map((m) => m.sessionId))].map((id) => {
    const own = messages.filter((m) => m.sessionId === id);
    return {
      id,
      origin: "studio",
      startedAt: own[0]?.ts ?? DEMO_NOW,
      endedAt: own.at(-1)?.ts ?? DEMO_NOW,
      messages: own.length,
      serverName: serverById(own[0]?.serverId ?? "").name,
      fileName: null,
    };
  });
}

function querySpans(filter: SpanFilter) {
  const ofServer = new Set(
    SPANS.filter(
      (s) =>
        s.parentId === null && (s.attributes as { serverId?: string }).serverId === filter.serverId,
    ).map((s) => s.traceId),
  );
  return SPANS.filter(
    (s) =>
      (!filter.traceId || s.traceId === filter.traceId) &&
      (!filter.serverId || ofServer.has(s.traceId)) &&
      (!filter.rootsOnly || s.parentId === null),
  ).slice(-(filter.limit ?? 1000));
}

function queryHistory(filter: HistoryFilter) {
  const search = filter.search?.toLowerCase() ?? "";
  return HISTORY.filter(
    (e) =>
      (!filter.serverId || e.serverId === filter.serverId) &&
      (filter.beforeId === undefined || e.id < filter.beforeId) &&
      `${e.target} ${JSON.stringify(e.arguments)} ${e.error ?? ""}`.toLowerCase().includes(search),
  ).slice(0, filter.limit ?? 100);
}

function sessionUsage(sessionId: string, model: unknown): SessionUsage {
  const messages = MESSAGES.filter((m) => m.sessionId === sessionId);
  const calls = messages.filter((m) => m.method === "tools/call");
  const ids = new Set(calls.map((m) => m.jsonrpcId));
  const sum = (list: typeof messages) => list.reduce((total, m) => total + (m.tokens ?? 0), 0);
  const argumentTokens = sum(calls);
  const resultTokens = sum(messages.filter((m) => !m.method && ids.has(m.jsonrpcId)));
  const definitionTokens = sum(messages) - argumentTokens - resultTokens;
  return {
    calls: calls.length,
    argumentTokens,
    resultTokens,
    definitionTokens,
    tokenSource: "estimate",
    cost: priced(argumentTokens + resultTokens + definitionTokens, model),
  };
}

function lint(tools: ToolInfo[]): LintReport {
  return {
    findings: tools
      .filter((t) => (t.description?.length ?? 0) < 20)
      .map((t) => ({
        tool: t.name,
        rule: "vagueDescription",
        severity: "warning",
        message: "The description does not say what the tool does.",
        related: [],
      })),
    toolsChecked: tools.length,
    totalTokens: tools.reduce((total, t) => total + tokensOf(t), 0),
  };
}

function contextCost(tools: ToolInfo[], model: unknown): ContextCost {
  const costs = tools
    .map((t) => ({ name: t.name, tokens: tokensOf(t) }))
    .sort((a, b) => b.tokens - a.tokens);
  const tokens = costs.reduce((total, t) => total + t.tokens, 0);
  return { tokens, tools: costs, tokenSource: "estimate", cost: priced(tokens, model) };
}

/** The saved requests of the sample collections that belong to the server. */
function callOffers({ id }: { id: string }): CallOffer[] {
  const readOnly = (tool: string) =>
    (TOOLS[id] ?? []).some(
      (t) =>
        t.name === tool &&
        (t.annotations as { readOnlyHint?: boolean } | null)?.readOnlyHint === true,
    );
  return COLLECTIONS.requests.flatMap(({ id: requestId, serverId, method, ...r }) =>
    serverId === id && method === "tools/call" && r.toolName !== null
      ? [
          {
            requestId,
            name: r.name,
            tool: r.toolName,
            arguments: r.arguments,
            readOnly: readOnly(r.toolName),
          },
        ]
      : [],
  );
}

/** A sample baseline of the server; only the one of the weather server differs from it. */
function compareBaseline({ id, name }: { id: string; name: string }): BaselineComparison {
  const side = (tools: ToolInfo[]): Baseline => ({
    format: "mcp-studio-baseline",
    version: 1,
    server: { name, version: "1.4.0" },
    protocolVersion: "2025-11-25",
    tools: [...tools].sort((a, b) => a.name.localeCompare(b.name)),
    resources: RESOURCES[id] ?? [],
    resourceTemplates: RESOURCE_TEMPLATES[id] ?? [],
    prompts: PROMPTS[id] ?? [],
  });
  const tools = TOOLS[id] ?? [];
  const earlier = structuredClone(tools);
  const changes: Change[] = [];
  const forecastTool = earlier.find((t) => t.name === "get_forecast");
  if (id === WEATHER && forecastTool) {
    const schema = forecastTool.inputSchema as { properties: Record<string, unknown> };
    schema.properties["units"] = { type: "string", enum: ["metric", "imperial"] };
    forecastTool.description = "Returns the weather forecast of a city.";
    const change = { subject: "tool", name: "get_forecast" } as const;
    changes.push(
      {
        ...change,
        kind: "changed",
        path: "description",
        impact: "compatible",
        message: "description changed",
        values: null,
      },
      {
        ...change,
        kind: "removed",
        path: "inputSchema.properties.units",
        impact: "breaking",
        message: 'property "units" removed',
        values: null,
      },
    );
  }
  const names = tools.map((t) => t.name).sort();
  const tokensIn = (list: ToolInfo[], tool: string) => tokensOf(list.find((t) => t.name === tool));
  const total = (list: ToolInfo[]) => list.reduce((sum, t) => sum + tokensOf(t), 0);
  return {
    before: side(earlier),
    after: side(tools),
    comparison: {
      changes,
      tools: names.map((tool) => ({
        name: tool,
        before: tokensIn(earlier, tool),
        after: tokensIn(tools, tool),
      })),
      tokensBefore: total(earlier),
      tokensAfter: total(tools),
      tokenSource: "estimate",
    },
    callsNotRun: [],
  };
}

function callTool({ callId, toolName, arguments: input }: ToolCallRequest) {
  const cityName = (input as { city?: unknown } | null)?.city;
  const result =
    toolName === "get_forecast"
      ? forecast(typeof cityName === "string" && cityName !== "" ? cityName : "Zurich")
      : { content: [{ type: "text", text: `Sample answer of ${toolName}` }], isError: false };
  // The sample tools declare no output schema.
  const outputCheck = { status: "notChecked" } as const;
  return { callId, result, isError: false, cancelled: false, durationMs: 240, outputCheck };
}

/** A backend with the sample data; the weather server is connected. */
export function createDemoBackend(): DemoBackend {
  const connected = new Set([WEATHER]);
  const logLevels = new Map<string, string>();
  const status = (serverId: string) => ({
    serverId,
    sessionId: null,
    state: connected.has(serverId) ? "connected" : "disconnected",
    message: null,
  });

  const answers: Answers = {
    // App shell, sidebar and start page
    app_info: () => ({ name: "MCP Studio", version: "1.0.0" }),
    update_check: () => null,
    demo_server_path: () => "/opt/mcp-studio/mcp-studio-testserver",
    server_list: () => SERVERS,
    tool_definition_changes: () => [],
    server_get: (a) => serverById(text(a, "id")),
    environment_list: () => ENVIRONMENTS,
    collections_tree: () => COLLECTIONS,
    client_requests_pending: () => [],
    proxy_set_environment: () => undefined,

    // Server page
    server_connect: (a, backend) => {
      const { id } = serverById(text(a, "id"));
      connected.add(id);
      backend.emit("mcp://status", status(id));
    },
    server_disconnect: (a, backend) => {
      const id = text(a, "id");
      connected.delete(id);
      logLevels.delete(id);
      backend.emit("mcp://status", status(id));
    },
    server_logs: (a) =>
      text(a, "id") === WEATHER
        ? [
            {
              serverId: WEATHER,
              source: "studio",
              level: "info",
              line: "Connected to https://weather.example.com/mcp",
              ts: DEMO_NOW - 180_000,
            },
          ]
        : [],
    server_details: (a) => {
      const server = serverById(text(a, "id"));
      return {
        protocolVersion: "2025-11-25",
        requestedProtocolVersion: null,
        name: server.name,
        version: "1.4.0",
        instructions: "Sample server of the demo.",
        capabilities: { tools: {} },
        hasTools: true,
        hasResources: server.id in RESOURCES,
        hasPrompts: server.id in PROMPTS,
        canSubscribe: false,
        hasCompletions: server.id === WEATHER,
        hasLogging: server.id === WEATHER,
      };
    },
    tools_list: (a) => TOOLS[text(a, "id")] ?? [],
    resources_list: (a) => RESOURCES[text(a, "id")] ?? [],
    resource_templates_list: (a) => RESOURCE_TEMPLATES[text(a, "id")] ?? [],
    prompts_list: (a) => PROMPTS[text(a, "id")] ?? [],
    baseline_call_offers: (a) => callOffers(serverById(text(a, "id"))),
    baseline_save: (a) => {
      serverById(text(a, "id"));
      return { calls: (a["calls"] as unknown[]).length, failed: 0 };
    },
    baseline_calls: (a) => ({
      revision: "demo",
      calls: callOffers(serverById(text(a, "id"))).map((offer, index) => ({
        index,
        name: offer.name,
        tool: offer.tool,
        arguments: offer.arguments,
        readOnly: offer.readOnly,
      })),
    }),
    baseline_compare: (a) => compareBaseline(serverById(text(a, "id"))),
    session_state: (a) => ({ subscriptions: [], logLevel: logLevels.get(text(a, "id")) ?? null }),
    server_set_log_level: (a) => void logLevels.set(text(a, "id"), text(a, "level")),
    oauth_status: () => false,
    resource_read: (a) => ({
      contents: [
        text(a, "uri").startsWith("ui://")
          ? {
              uri: text(a, "uri"),
              mimeType: "text/html;profile=mcp-app",
              text: "<!doctype html><title>Issues</title>",
            }
          : { uri: text(a, "uri"), mimeType: "text/plain", text: "-1 °C, light snow" },
      ],
    }),
    prompt_get: (a) => ({
      messages: [
        {
          role: "user",
          content: {
            type: "text",
            text: `Plan a day in ${String((a["arguments"] as Args)["city"])}.`,
          },
        },
      ],
    }),
    completion_complete: (a) => ({
      values: CITIES.filter((c) => c.toLowerCase().startsWith(text(a, "value").toLowerCase())),
      hasMore: false,
    }),
    proxy_info: () => ({
      controlPort: 47_100,
      proxyBinary: "/opt/mcp-studio/mcp-studio-proxy",
      discoveryFile: "/home/demo/.local/share/mcp-studio/proxy.json",
      httpPort: 47_101,
    }),
    tools_lint: (a) => lint(a["tools"] as ToolInfo[]),
    tools_context_cost: (a) => contextCost(a["tools"] as ToolInfo[], a["model"]),
    server_docs: (a) =>
      [
        `# ${serverById(text(a, "serverId")).name}`,
        ...(a["tools"] as ToolInfo[]).map((t) => `## ${t.name}\n\n${t.description ?? ""}`),
      ].join("\n\n"),

    // Tool call, inspector, traces, history
    tool_call: (a) => callTool(a["request"] as ToolCallRequest),
    history_list: (a) => queryHistory(a["filter"] as HistoryFilter),
    messages_query: (a) => queryMessages(a["filter"] as Partial<MessageFilter>),
    // No sample tool declares an output schema.
    message_output_check: () => ({ status: "notChecked" }),
    session_usage: (a) => sessionUsage(text(a, "sessionId"), a["model"]),
    mock_list: () => [],
    session_list: (a) => sessionsOf(a["serverId"]),
    session_export_rules: () => ({ patterns: [], paths: [] }),
    session_export_preview: (a) => {
      const messages = MESSAGES.filter((m) => m.sessionId === text(a, "sessionId"));
      return {
        masked: { secrets: 0, headers: 0, bearerTokens: 0, namedValues: 0 },
        messages: messages.length,
        lastMessageId: messages.at(-1)?.id ?? 0,
        open: false,
        patterns: [],
        paths: [],
        sample: null,
      };
    },
    spans_query: (a) => querySpans(a["filter"] as SpanFilter),
    trace_export_config: () => ({
      enabled: false,
      endpoint: "http://localhost:4318",
      headers: {},
    }),
    trace_export_status: () => ({
      lastAttemptAt: null,
      lastSuccessAt: null,
      lastError: null,
      exported: 0,
    }),

    // Flows, suites and comparison
    flow_list: () => [{ id: FLOW_ID, flow: FLOW, updatedAt: DEMO_NOW - 7_200_000 }],
    flow_get: (a) => {
      if (a["id"] !== FLOW_ID) throw new Error(`unknown flow ${text(a, "id")}`);
      return { id: FLOW_ID, flow: FLOW, updatedAt: DEMO_NOW - 7_200_000 };
    },
    flow_validate: () => ({ issues: [], warnings: [], uncheckedServers: [] }),
    flow_to_yaml: () => FLOW_YAML,
    flow_run_list: (a) =>
      a["flowId"] === null || a["flowId"] === FLOW_ID
        ? [
            {
              id: RUN.id,
              flowId: FLOW_ID,
              flowName: FLOW.name,
              status: RUN.status,
              startedAt: RUN.startedAt,
              endedAt: RUN.endedAt,
              error: null,
              replayOf: null,
            },
          ]
        : [],
    flow_run_get: () => RUN,
    tool_policy_get: () => ({ allow: ["Weather/get_forecast"] }),
    test_suite_list: (a) => SUITES.filter((s) => s.serverId === a["serverId"]),

    // Settings, providers, prices, clients and import
    mcp_registry_address: () => "https://registry.modelcontextprotocol.io",
    retention_get: () => ({ maxAgeDays: 30, maxMessages: 100_000 }),
    storage_info: () => ({
      databaseBytes: 4_194_304,
      messages: MESSAGES.length,
      historyEntries: HISTORY.length,
    }),
    provider_status: () => ({
      settings: { ollamaUrl: "http://localhost:11434", openaiUrl: "https://api.openai.com" },
      anthropicKey: true,
      openaiKey: false,
    }),
    ollama_models: () => ["llama3.1:8b", "qwen3:14b"],
    price_list: () => PRICES,
    token_counting_status: () => ({ model: "claude-sonnet-5-5", hasKey: true }),
    client_entries: () => ({
      entries: [
        {
          client: "Claude Code (user)",
          origin: "top level",
          kind: "http",
          summary: "https://weather.example.com/mcp",
          routed: false,
          routeId: null,
          unsupported: null,
          path: "/home/demo/.claude.json",
          pointer: "/mcpServers",
          name: "weather",
        },
      ],
      unreadable: [],
    }),
    import_sources: () => [
      { label: "Claude Code (user)", path: "/home/demo/.claude.json", exists: true },
    ],
    import_preview: () => [
      { input: serverById(WEATHER), origin: "Claude Code", duplicate: true, unsupported: null },
    ],
  };

  return new DemoBackend(answers, { "mcp://status": () => [...connected].map(status) });
}
