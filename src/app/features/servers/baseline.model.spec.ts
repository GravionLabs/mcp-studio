import { Injector } from "@angular/core";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type {
  Baseline,
  BaselineComparison,
  CallOffer,
  CallPlan,
  Change,
  ToolInfo,
} from "../../core/bindings";
import { IpcError } from "../../core/ipc-error";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import {
  BASELINE_DIALOG_TITLE,
  baselineView,
  compareConfirmed,
  confirmedCalls,
  offerRows,
  planRows,
  pointers,
  saveBaseline,
  saveCalls,
  startCompare,
  startSave,
} from "./baseline.model";

const tool = (name: string, description: string, properties: object): ToolInfo => ({
  name,
  title: null,
  description,
  inputSchema: { type: "object", properties } as ToolInfo["inputSchema"],
  outputSchema: null,
  annotations: null,
});

const side = (parts: Partial<Baseline>): Baseline => ({
  format: "mcp-studio-baseline",
  version: 1,
  server: { name: "srv", version: "1.0.0" },
  protocolVersion: "2025-11-25",
  tools: [],
  resources: [],
  resourceTemplates: [],
  prompts: [],
  ...parts,
});

const change = (parts: Partial<Change>): Change => ({
  kind: "changed",
  subject: "tool",
  name: "search",
  path: "",
  impact: "compatible",
  message: "changed",
  values: null,
  ...parts,
});

function result(
  before: Partial<Baseline>,
  after: Partial<Baseline>,
  changes: Change[],
  comparison: Partial<BaselineComparison["comparison"]> = {},
): BaselineComparison {
  return {
    before: side(before),
    after: side(after),
    comparison: {
      changes,
      tools: [],
      tokensBefore: 0,
      tokensAfter: 0,
      tokenSource: "estimate",
      ...comparison,
    },
    callsNotRun: [],
  };
}

const rowsOf = (comparison: BaselineComparison) =>
  baselineView(comparison).groups.flatMap((g) =>
    g.changes.map((c) => c.rows.map((r) => [r.path, r.before, r.after])),
  );

describe("baselineView", () => {
  it("lists breaking changes first, then unknown and compatible ones, each with words", () => {
    const view = baselineView(
      result({}, {}, [
        change({ impact: "compatible", message: "title changed" }),
        change({ impact: "unknown", message: "unknown, please check" }),
        change({ impact: "breaking", message: "removed", subject: "resourceTemplate" }),
      ]),
    );
    expect(view.groups.map((g) => [g.title, g.icon])).toEqual([
      ["Breaking changes", "✖"],
      ["Unknown changes, please check", "?"],
      ["Compatible changes", "✓"],
    ]);
    expect(view.groups[0]!.changes[0]).toMatchObject({
      target: "Resource template search",
      message: "removed",
    });
  });

  it("has no group without changes", () => {
    expect(baselineView(result({}, {}, [])).groups).toEqual([]);
  });

  it("shows for each change only the differences at its path", () => {
    const before = { tools: [tool("search", "old", { q: { type: "string" }, "a.b": {} })] };
    const after = { tools: [tool("search", "new", { q: { type: "integer" } })] };
    expect(
      rowsOf(
        result(before, after, [
          change({ path: "description" }),
          change({ path: "inputSchema.properties.q.type" }),
          change({ path: "inputSchema.properties.a.b" }),
        ]),
      ),
    ).toEqual([
      [["/description", "old", "new"]],
      [["/inputSchema/properties/q/type", "string", "integer"]],
      [["/inputSchema/properties/a.b", "{}", ""]],
    ]);
  });

  it("shows the added parent of a path and every field of a removed definition", () => {
    const before = { tools: [tool("search", "d", {})] };
    const after = { tools: [{ ...tool("search", "d", {}), outputSchema: { type: "object" } }] };
    expect(rowsOf(result(before, after, [change({ path: "outputSchema.type" })]))[0]![0]![0]).toBe(
      "/outputSchema",
    );
    const removed = rowsOf(result(before, {}, [change({ kind: "removed" })]))[0]!;
    expect(removed.map((row) => row[0])).toEqual(["/description", "/inputSchema", "/name"]);
    expect(removed.every((row) => row[2] === "")).toBe(true);
  });

  it("finds prompt arguments by name, and resources, templates and the server", () => {
    const prompt = (required: boolean) => ({
      name: "plan",
      title: null,
      description: null,
      arguments: [{ name: "city", description: null, required }],
    });
    const resource = (name: string) => ({
      uri: "x://a",
      name,
      title: null,
      description: null,
      mimeType: null,
    });
    const template = (name: string) => ({
      uriTemplate: "x://{a}",
      name,
      title: null,
      description: null,
      mimeType: null,
    });
    const rows = rowsOf(
      result(
        {
          prompts: [prompt(false)],
          resources: [resource("A")],
          resourceTemplates: [template("T")],
        },
        {
          prompts: [prompt(true)],
          resources: [resource("B")],
          resourceTemplates: [template("U")],
          server: { name: "srv", version: "2.0.0" },
        },
        [
          change({ subject: "prompt", name: "plan", path: "arguments.city" }),
          change({ subject: "resource", name: "x://a", path: "name" }),
          change({ subject: "resourceTemplate", name: "x://{a}", path: "name" }),
          change({ subject: "server", name: "srv", path: "version" }),
        ],
      ),
    );
    expect(rows).toEqual([
      [["/arguments/city/required", "false", "true"]],
      [["/name", "A", "B"]],
      [["/name", "T", "U"]],
      [["/version", "1.0.0", "2.0.0"]],
    ]);
  });

  it("compares a name that is listed twice as a whole", () => {
    const before = { tools: [tool("search", "a", {}), tool("search", "b", {})] };
    const after = { tools: [tool("search", "a", {}), tool("search", "c", {})] };
    expect(rowsOf(result(before, after, [change({})]))[0]).toEqual([
      ["/listed/1/description", "b", "c"],
    ]);
  });

  it("shows the tokens per tool and for the server with plus or minus", () => {
    const view = baselineView(
      result({}, {}, [], {
        tools: [
          { name: "added", before: null, after: 12 },
          { name: "gone", before: 30, after: null },
          { name: "same", before: 5, after: 5 },
        ],
        tokensBefore: 35,
        tokensAfter: 17,
      }),
    );
    expect(view.tools).toEqual([
      { name: "added", before: "—", after: "~12 tokens", delta: "+12" },
      { name: "gone", before: "~30 tokens", after: "—", delta: "−30" },
      { name: "same", before: "~5 tokens", after: "~5 tokens", delta: "±0" },
    ]);
    expect(view.server).toEqual({
      name: "All tools",
      before: "~35 tokens",
      after: "~17 tokens",
      delta: "−18",
    });
  });
});

const offer = (requestId: string, readOnly: boolean): CallOffer => ({
  requestId,
  name: `call ${requestId}`,
  tool: "search",
  arguments: { q: "{{city}}" },
  readOnly,
});

const plan = (...readOnly: boolean[]): CallPlan => ({
  revision: "r1",
  calls: readOnly.map((r, index) => ({
    index,
    name: `call ${index}`,
    tool: "search",
    arguments: {},
    readOnly: r,
  })),
});

describe("the list of calls", () => {
  it("marks a tool that is not read-only and does not select it at first", () => {
    for (const rows of [
      offerRows([offer("a", true), offer("b", false)]),
      planRows(plan(true, false)),
    ]) {
      expect(rows.map((r) => [r.marked, r.selected])).toEqual([
        [false, true],
        [true, false],
      ]);
    }
    expect(offerRows([offer("a", true)])[0]!.arguments).toBe('{"q":"{{city}}"}');
  });

  it("saves and confirms only the selected calls", () => {
    const rows = offerRows([offer("a", true), offer("b", false)]);
    rows[0] = { ...rows[0]!, exact: true, ignore: " /at \n\n/content/*/a b\n" };
    expect(saveCalls(rows)).toEqual([
      { requestId: "a", exact: true, ignore: ["/at", "/content/*/a b"] },
    ]);
    expect(confirmedCalls("r1", planRows(plan(false, true, true)))).toEqual({
      revision: "r1",
      indices: [1, 2],
    });
    expect(pointers("")).toEqual([]);
  });

  it("shows a change of a response with its two sides, and the calls that were not run", () => {
    const changed = (kind: Change["kind"], path: string) =>
      change({
        subject: "call",
        name: "c",
        kind,
        path,
        values: { before: kind === "added" ? null : 1, after: kind === "removed" ? null : "x" },
      });
    const compared = {
      ...result({}, {}, [changed("removed", "/a"), changed("added", "/b"), changed("changed", "")]),
      callsNotRun: ["other"],
    };
    expect(rowsOf(compared)).toEqual([
      [["/a", "1", ""]],
      [["/b", "", "x"]],
      [["response", "1", "x"]],
    ]);
    expect(baselineView(compared).groups[0]!.changes[0]!.target).toBe("Call c");
    expect(baselineView(compared).callsNotRun).toEqual(["other"]);
  });
});

describe("saving and comparing", () => {
  const server = { id: "s1", name: "My Server" };
  const nothing = { calls: [], ignore: [] };

  function setup(path: string | null, answers: Parameters<typeof fakeIpc>[0] = {}) {
    const ipc = fakeIpc(answers);
    const asked: unknown[][] = [];
    const toasts: unknown[][] = [];
    const services = {
      ipc: Injector.create({ providers: ipc.providers }).get(TauriIpcService),
      files: {
        pickSavePath: async (...args: unknown[]) => (asked.push(args), path),
        pickOpenPath: async (...args: unknown[]) => (asked.push(args), path),
      },
      toasts: {
        success: (message: string) => toasts.push([message]),
        fail: (context: string, error: unknown) => toasts.push([context, error]),
      },
    };
    return { ipc, asked, toasts, services };
  }

  it("saves at once, suggesting a name, when the server has no saved requests", async () => {
    const { ipc, asked, toasts, services } = setup("/tmp/b.json", {
      baselineCallOffers: [],
      baselineSave: { calls: 0, failed: 0 },
    });
    expect(await startSave(services, server, "env")).toBeNull();
    expect(asked).toEqual([["my-server.baseline.json"]]);
    expect(ipc.calls.at(-1)).toEqual({
      command: "baselineSave",
      args: ["s1", "/tmp/b.json", [], [], "env"],
    });
    expect(toasts).toEqual([["Saved the baseline of My Server"]]);
  });

  it("asks first when there are saved requests, and says which calls failed", async () => {
    const { ipc, toasts, services } = setup("/tmp/b.json", {
      baselineCallOffers: [offer("a", true)],
      baselineSave: { calls: 2, failed: 1 },
    });
    expect(await startSave(services, server, null)).toMatchObject({ mode: "save", serverId: "s1" });
    expect(ipc.calls.map((c) => c.command)).toEqual(["baselineCallOffers"]);
    expect(await saveBaseline(services, server, nothing, null)).toBe(true);
    expect(toasts).toEqual([
      ["Saved the baseline of My Server, 1 of its calls failed and are stored as failing"],
    ]);
  });

  it("does nothing when a dialog is cancelled", async () => {
    const { ipc, toasts, services } = setup(null);
    expect(await saveBaseline(services, server, nothing, null)).toBe(false);
    expect(await startCompare(services, "s1", null)).toBeNull();
    expect(ipc.calls).toEqual([]);
    expect(toasts).toEqual([]);
  });

  it("reports a baseline that could not be saved", async () => {
    const { toasts, services } = setup("/tmp/b.json");
    expect(await saveBaseline(services, server, nothing, null)).toBe(false);
    expect(await startSave(services, server, null)).toBeNull();
    expect(toasts).toEqual([
      ["Could not save the baseline", expect.any(Error)],
      ["Could not save the baseline", expect.any(Error)],
    ]);
  });

  it("compares a file without calls at once", async () => {
    const { ipc, asked, services } = setup("/tmp/b.json", {
      baselineCalls: plan(),
      baselineCompare: result({}, {}, []),
    });
    expect(await startCompare(services, "s1", null)).toMatchObject({ view: { groups: [] } });
    expect(asked).toEqual([[["json"], BASELINE_DIALOG_TITLE]]);
    expect(ipc.calls.at(-1)).toEqual({
      command: "baselineCompare",
      args: ["s1", "/tmp/b.json", null, null],
    });
  });

  it("runs no call before the list is confirmed", async () => {
    const { ipc, services } = setup("/tmp/b.json", {
      baselineCalls: plan(true, false),
      baselineCompare: result({}, {}, []),
    });
    const pending = await startCompare(services, "s1", "env");
    expect(ipc.calls.map((c) => c.command)).toEqual(["baselineCalls"]);
    if (!pending || !("mode" in pending) || pending.mode !== "compare") throw new Error("no list");
    expect(await compareConfirmed(services, pending, "env")).toMatchObject({ view: {} });
    expect(ipc.calls.at(-1)).toEqual({
      command: "baselineCompare",
      args: ["s1", "/tmp/b.json", { revision: "r1", indices: [0] }, "env"],
    });
  });

  it("gives the message of the core for a refused file or run", async () => {
    const message = "not a baseline file: expected value at line 1 column 1";
    const refuse = () => {
      throw new IpcError("baseline_compare", message);
    };
    const { services } = setup("/tmp/b.json", { baselineCalls: refuse, baselineCompare: refuse });
    expect(await startCompare(services, "s1", null)).toEqual({ error: message });
    const pending = {
      serverId: "s1",
      mode: "compare",
      path: "/tmp/b.json",
      revision: "r1",
      rows: [],
    } as const;
    expect(await compareConfirmed(services, { ...pending, rows: [] }, null)).toEqual({
      error: message,
    });
  });
});
