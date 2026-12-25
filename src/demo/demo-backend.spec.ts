import { Injector } from "@angular/core";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { StatusEvent } from "../app/core/bindings";
import { FileDialogService } from "../app/core/file-dialog.service";
import { TauriIpcService } from "../app/core/tauri-ipc.service";
import { BASELINE_DIALOG_TITLE, baselineView } from "../app/features/servers/baseline.model";
import { demoProviders } from "./backend-providers";
import { FLOW_ID, SESSION, WEATHER } from "./data";

function demo() {
  const injector = Injector.create({ providers: [TauriIpcService, ...demoProviders()] });
  return { ipc: injector.get(TauriIpcService), files: injector.get(FileDialogService) };
}

/** Everything the views ask for when they show themselves. */
async function readEveryView(ipc: TauriIpcService) {
  const servers = await ipc.serverList();
  const perServer = await Promise.all(
    servers.map(async ({ id }) => {
      const tools = await ipc.toolsList(id);
      return [
        await ipc.serverGet(id),
        await ipc.serverDetails(id),
        tools,
        await ipc.resourcesList(id),
        await ipc.resourceTemplatesList(id),
        await ipc.promptsList(id),
        await ipc.sessionState(id),
        await ipc.serverLogs(id),
        await ipc.oauthStatus(id),
        await ipc.toolsLint(id, tools),
        await ipc.toolsContextCost(tools, "example-large"),
        await ipc.serverDocs(id, tools),
        await ipc.testSuiteList(id),
      ];
    }),
  );
  return [
    perServer,
    await Promise.all([
      ipc.appInfo(),
      ipc.updateCheck(),
      ipc.demoServerPath(),
      ipc.environmentList(),
      ipc.proxySetEnvironment(null),
      ipc.collectionsTree(),
      ipc.clientRequestsPending(),
      ipc.proxyInfo(),
      ipc.sessionList(null),
      ipc.mockList(),
      ipc.historyList({ serverId: null }),
      ipc.messagesQuery({ limit: 1000 }),
      ipc.sessionUsage(SESSION, "example-large"),
      ipc.spansQuery({ traceId: null, serverId: null, rootsOnly: true, limit: 200 }),
      ipc.traceExportConfig(),
      ipc.traceExportStatus(),
      ipc.flowList(),
      ipc.flowGet(FLOW_ID),
      ipc.flowValidate((await ipc.flowGet(FLOW_ID)).flow),
      ipc.flowToYaml((await ipc.flowGet(FLOW_ID)).flow),
      ipc.flowRunList(FLOW_ID),
      ipc.flowRunGet("demo-run"),
      ipc.toolPolicyGet(),
      ipc.retentionGet(),
      ipc.storageInfo(),
      ipc.providerStatus(),
      ipc.ollamaModels(),
      ipc.priceList(),
      ipc.tokenCountingStatus(),
      ipc.clientEntries(),
      ipc.importSources(),
      ipc.importPreview("/home/demo/.claude.json"),
    ]),
  ];
}

const callForecast = (ipc: TauriIpcService, city: string) =>
  ipc.toolCall({
    serverId: WEATHER,
    toolName: "get_forecast",
    arguments: { city },
    environmentId: null,
    callId: "call-1",
  });

beforeEach(() => {
  globalThis.__demoFailures = undefined;
});

afterEach(() => vi.restoreAllMocks());

describe("demo backend", () => {
  it("answers everything the views load", async () => {
    await readEveryView(demo().ipc);
    expect(globalThis.__demoFailures).toBeUndefined();
  });

  it("gives the same answers on every run, whatever the clock says", async () => {
    const first = await readEveryView(demo().ipc);
    vi.spyOn(Date, "now").mockReturnValue(0);
    vi.spyOn(Math, "random").mockReturnValue(0.5);
    expect(await readEveryView(demo().ipc)).toEqual(first);
  });

  it("has servers, a tool call with its result, an inspection and a trace", async () => {
    const { ipc } = demo();
    expect((await ipc.serverList()).map((s) => s.name)).toEqual([
      "Filesystem",
      "Issue tracker",
      "Weather",
    ]);
    const call = await callForecast(ipc, "Bern");
    expect(call).toMatchObject({ callId: "call-1", isError: false, cancelled: false });
    expect(call.result).toMatchObject({ structuredContent: { city: "Bern" } });
    expect((await ipc.messagesQuery()).map((m) => m.method)).toContain("tools/call");
    const spans = await ipc.spansQuery({ traceId: SESSION });
    expect(spans.map((s) => s.name)).toEqual(["Weather", "get_forecast", "get_alerts"]);
  });

  it("filters messages, spans and history like the app asks", async () => {
    const { ipc } = demo();
    const calls = await ipc.messagesQuery({ method: "tools/call" });
    expect(calls.map((m) => m.id)).toEqual([6, 7, 8, 9]);
    expect((await ipc.messagesQuery({ errorsOnly: true })).map((m) => m.id)).toEqual([9]);
    expect((await ipc.messagesQuery({ limit: 2 })).map((m) => m.id)).toEqual([8, 9]);
    expect(await ipc.messagesQuery({ serverId: "nobody" })).toEqual([]);
    const own = await ipc.messagesQuery({ sessionId: SESSION });
    expect(own.length).toBeGreaterThan(0);
    expect(own.every((m) => m.sessionId === SESSION)).toBe(true);
    expect(await ipc.messagesQuery({ sessionId: "nothing" })).toEqual([]);
    expect((await ipc.spansQuery({ rootsOnly: true })).map((s) => s.name)).toEqual(["Weather"]);
    expect(await ipc.spansQuery({ serverId: "nobody" })).toEqual([]);
    expect((await ipc.historyList({ search: "ZURICH" })).map((h) => h.id)).toEqual([1]);
    expect((await ipc.historyList({ beforeId: 2 })).map((h) => h.id)).toEqual([1]);
  });

  it("adds up the tokens of a session and prices them only for a known model", async () => {
    const { ipc } = demo();
    const usage = await ipc.sessionUsage(SESSION, "example-large");
    expect(usage).toMatchObject({
      calls: 2,
      argumentTokens: 25,
      resultTokens: 127,
      definitionTokens: 212,
    });
    expect(usage.cost?.amount).toBeCloseTo(0.001_092);
    expect((await ipc.sessionUsage(SESSION, null)).cost).toBeNull();
  });

  it("tells a new listener which server is connected, and every change after that", async () => {
    const { ipc } = demo();
    const seen: string[] = [];
    const stop = await ipc.listen<StatusEvent>("mcp://status", (e) =>
      seen.push(`${e.serverId}:${e.state}`),
    );
    await Promise.resolve();
    await ipc.serverDisconnect(WEATHER);
    await ipc.serverConnect("demo-files", null);
    stop();
    await ipc.serverDisconnect("demo-files");
    expect(seen).toEqual([
      "demo-weather:connected",
      "demo-weather:disconnected",
      "demo-files:connected",
    ]);
  });

  it("answers what the explorer of the connected server does", async () => {
    const { ipc } = demo();
    await ipc.serverSetLogLevel(WEATHER, "debug");
    expect((await ipc.sessionState(WEATHER)).logLevel).toBe("debug");
    expect(await ipc.resourceRead(WEATHER, "weather://stations")).toMatchObject({
      contents: [{ uri: "weather://stations" }],
    });
    expect(await ipc.promptGet(WEATHER, "plan_trip", { city: "Basel" })).toMatchObject({
      messages: [{ content: { text: "Plan a day in Basel." } }],
    });
    const found = await ipc.completionComplete(
      WEATHER,
      { type: "prompt", name: "plan_trip" },
      "city",
      "b",
      {},
    );
    expect(found.values).toEqual(["Basel", "Bern"]);
  });

  it("hands out copies, so the app cannot change the sample data", async () => {
    const { ipc } = demo();
    (await ipc.serverList()).pop();
    expect(await ipc.serverList()).toHaveLength(3);
  });

  it("fails for a server or a flow it does not have", async () => {
    const { ipc } = demo();
    await expect(ipc.serverGet("nobody")).rejects.toThrow("unknown server nobody");
    await expect(ipc.serverConnect("nobody", null)).rejects.toThrow("unknown server nobody");
    await expect(ipc.flowGet("nobody")).rejects.toThrow("unknown flow nobody");
    expect(globalThis.__demoFailures).toBeUndefined();
  });

  it("records a command without an answer", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { ipc } = demo();
    await expect(ipc.historyDeleteAll()).rejects.toThrow(
      'no answer for command "history_delete_all"',
    );
    await expect(ipc.call("toString")).rejects.toThrow("no answer");
    expect(globalThis.__demoFailures).toEqual(["history_delete_all", "toString"]);
  });

  it("saves and compares a baseline with a sample file", async () => {
    const { ipc, files } = demo();
    const path = await files.pickSavePath("weather.baseline.json");
    expect(path).not.toBeNull();
    expect(await files.pickOpenPath(["json"], BASELINE_DIALOG_TITLE)).toBe(path);
    const offers = await ipc.baselineCallOffers(WEATHER);
    const calls = offers.map((o) => ({ requestId: o.requestId, exact: false, ignore: [] }));
    expect(await ipc.baselineSave(WEATHER, path!, calls, [], null)).toEqual({
      calls: offers.length,
      failed: 0,
    });
    const plan = await ipc.baselineCalls(WEATHER, path!);
    expect(plan.calls.map((c) => c.name)).toEqual(offers.map((o) => o.name));
    expect(offers.length).toBeGreaterThan(0);
    const view = baselineView(await ipc.baselineCompare(WEATHER, path!, null, null));
    expect(view.groups.map((g) => g.impact)).toEqual(["breaking", "compatible"]);
    expect(view.groups.flatMap((g) => g.changes).every((c) => c.rows.length > 0)).toBe(true);
    expect(baselineView(await ipc.baselineCompare("demo-files", path!, null, null)).groups).toEqual(
      [],
    );
    expect(globalThis.__demoFailures).toBeUndefined();
  });

  it("treats every other file pick as cancelled", async () => {
    const { files } = demo();
    expect(await files.pickOpenPath()).toBeNull();
    expect(await files.pickSavePath("flow.json")).toBeNull();
  });
});

describe("production build", () => {
  const angular = JSON.parse(readFileSync("angular.json", "utf8"));
  const build = angular.projects["mcp-studio"].architect.build;

  it("swaps the backend in the demo configuration only", () => {
    expect(build.configurations.demo.fileReplacements).toEqual([
      {
        replace: "src/app/core/backend-providers.ts",
        with: "src/demo/backend-providers.ts",
      },
    ]);
    expect(build.configurations[build.defaultConfiguration].fileReplacements).toBeUndefined();
    expect(build.options.fileReplacements).toBeUndefined();
  });

  it("imports no demo code from the app", () => {
    const sources = readdirSync("src/app", { recursive: true, encoding: "utf8" })
      .concat("../main.ts")
      .filter((file) => file.endsWith(".ts"));
    const importing = sources.filter((file) =>
      /(from|import\()\s*["'][./]*\.\/demo\//.test(readFileSync(join("src/app", file), "utf8")),
    );
    expect(sources.length).toBeGreaterThan(50);
    expect(importing).toEqual([]);
  });
});
