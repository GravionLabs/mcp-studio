import { describe, expect, it, vi } from "vitest";
import type {
  FlowRecord,
  SavedRequest,
  ServerDefinition,
  TestSuite,
  ToolInfo,
} from "../../core/bindings";
import type { ConnectionState } from "../../core/connection-status.service";
import { memoryStore } from "../../core/storage";
import {
  connectionCommands,
  diffCommands,
  fixedCommands,
  flowCommands,
  readRecent,
  readShortcuts,
  requestCommands,
  serverCommands,
  suiteCommands,
  toolCommands,
  writeRecent,
  writeShortcuts,
} from "./commands.model";

function deps(open = false) {
  return {
    navigate: vi.fn(),
    toggleTheme: vi.fn(),
    toggleInspector: vi.fn(),
    palette: { isOpen: () => open, open: vi.fn() },
    playground: vi.fn<() => { canRun(): boolean; run(): void } | null>(() => null),
    inspector: { canStep: vi.fn(() => false), step: vi.fn(), search: vi.fn() },
  };
}

describe("fixedCommands", () => {
  it("has every page, both actions and the palette, with stable ids", () => {
    expect(fixedCommands(deps()).map(({ id, title }) => [id, title])).toEqual([
      ["page:start", "Start page"],
      ["page:servers-new", "New server"],
      ["page:servers-import", "Import servers"],
      ["page:servers-registry", "Browse registry"],
      ["page:environments", "Manage environments"],
      ["page:history", "History"],
      ["page:flows", "Flows"],
      ["page:suites", "Suites"],
      ["page:compare", "Compare"],
      ["page:mocks", "Mocks"],
      ["page:providers", "Providers"],
      ["page:traces", "Traces"],
      ["page:prices", "Prices"],
      ["page:clients", "Clients"],
      ["page:settings", "Settings"],
      ["page:shortcuts", "Keyboard shortcuts"],
      ["action:theme", "Toggle light and dark theme"],
      ["action:inspector", "Show or hide the inspector"],
      ["playground:run", "Run the tool"],
      ["inspector:search", "Search the payloads in the inspector"],
      ["inspector:next", "Next message in the inspector"],
      ["inspector:previous", "Previous message in the inspector"],
      ["palette:open", "Open the command palette"],
    ]);
  });

  it("opens the route of each page", () => {
    const target = deps();
    for (const command of fixedCommands(target)) {
      if (command.id.startsWith("page:")) command.run();
    }

    expect(target.navigate.mock.calls.map(([url]) => url)).toEqual([
      "/",
      "/servers/new",
      "/servers/import",
      "/servers/registry",
      "/environments",
      "/history",
      "/flows",
      "/suites",
      "/compare",
      "/mocks",
      "/providers",
      "/traces",
      "/prices",
      "/clients",
      "/settings",
      "/settings?page=shortcuts",
    ]);
  });

  const command = (target: ReturnType<typeof deps>, id: string) =>
    fixedCommands(target).find((each) => each.id === id)!;

  it("has the keys of the tool and inspector commands", () => {
    const keys = ["playground:run", "inspector:search", "inspector:next", "inspector:previous"].map(
      (id) => command(deps(), id).shortcut,
    );

    expect(keys).toEqual(["Mod+Enter", "Mod+Shift+F", "J", "K"]);
  });

  it("runs the tool only with an open playground that can run", () => {
    const target = deps();
    const run = command(target, "playground:run");
    expect(run.enabled?.()).toBe(false);

    const playground = { canRun: vi.fn(() => false), run: vi.fn() };
    target.playground.mockReturnValue(playground);
    expect(run.enabled?.()).toBe(false);

    playground.canRun.mockReturnValue(true);
    expect(run.enabled?.()).toBe(true);
    run.run();
    expect(playground.run).toHaveBeenCalledOnce();
  });

  it("searches the inspector at any time, and steps only when there is something to step to", () => {
    const target = deps();
    command(target, "inspector:search").run();
    expect(target.inspector.search).toHaveBeenCalledOnce();

    const next = command(target, "inspector:next");
    const previous = command(target, "inspector:previous");
    expect([next.enabled?.(), previous.enabled?.()]).toEqual([false, false]);
    target.inspector.canStep.mockReturnValue(true);
    expect([next.enabled?.(), previous.enabled?.()]).toEqual([true, true]);

    next.run();
    previous.run();
    expect(target.inspector.step.mock.calls).toEqual([[1], [-1]]);
  });

  it("offers to open the palette with Mod+K only while it is closed", () => {
    const open = (isOpen: boolean) =>
      fixedCommands(deps(isOpen)).find((command) => command.id === "palette:open")!;

    expect(open(false).shortcut).toBe("Mod+K");
    expect(open(false).enabled?.()).toBe(true);
    expect(open(true).enabled?.()).toBe(false);
  });
});

const server = (id: string, name: string) => ({ id, name }) as ServerDefinition;
const request = (patch: Partial<SavedRequest>) =>
  ({
    id: "r1",
    name: "Echo hi",
    serverId: "a",
    toolName: "echo",
    collectionId: "c",
    ...patch,
  }) as SavedRequest;
const SERVERS = [server("a", "Alpha"), server("b", "Beta")];
const FOLDERS = [{ id: "c", label: "Smoke / Basics" }];

describe("serverCommands", () => {
  it("has one command per server that opens its page", () => {
    const open = vi.fn();
    const commands = serverCommands(SERVERS, open);

    expect(commands.map(({ id, title }) => [id, title])).toEqual([
      ["server:a", "Alpha"],
      ["server:b", "Beta"],
    ]);
    commands[1]!.run();
    expect(open).toHaveBeenCalledWith(["/servers", "b"], undefined);
    expect(serverCommands([], open)).toEqual([]);
  });
});

describe("toolCommands", () => {
  it("tells equal tool names apart by server and is found by title and name", () => {
    const open = vi.fn();
    const tools: Record<string, ToolInfo[]> = {
      a: [{ name: "a/b?", title: "Ask" }],
      b: [{ name: "a/b?" }],
    };
    const commands = toolCommands(SERVERS, (id) => tools[id] ?? [], open);

    expect(commands).toMatchObject([
      { id: "tool:a:a/b?", title: "Ask", keywords: ["a/b?"], detail: "Alpha" },
      { id: "tool:b:a/b?", title: "a/b?", keywords: ["a/b?"], detail: "Beta" },
    ]);
    commands[0]!.run();
    expect(open).toHaveBeenCalledWith(["/servers", "a", "tools", "a/b?"], undefined);
  });

  it("has nothing for a server that offers no tools now", () => {
    expect(toolCommands(SERVERS, () => [], vi.fn())).toEqual([]);
  });
});

describe("requestCommands", () => {
  it("opens the playground with the request and shows the folder path", () => {
    const open = vi.fn();
    const [command] = requestCommands([request({})], FOLDERS, SERVERS, open);

    expect(command).toMatchObject({
      id: "request:r1",
      title: "Echo hi",
      detail: "Smoke / Basics",
      keywords: ["Smoke / Basics"],
    });
    command!.run();
    expect(open).toHaveBeenCalledWith(["/servers", "a", "tools", "echo"], { request: "r1" });
  });

  it("leaves out a request without a tool and one of a deleted server", () => {
    const requests = [request({ toolName: null }), request({ id: "r2", serverId: "gone" })];

    expect(requestCommands(requests, FOLDERS, SERVERS, vi.fn())).toEqual([]);
  });
});

describe("flowCommands", () => {
  it("opens a flow in the editor and its run panel on the Flows page", () => {
    const open = vi.fn();
    const commands = flowCommands([{ id: "f1", flow: { name: "Triage" } } as FlowRecord], open);

    expect(commands.map(({ id, title }) => [id, title])).toEqual([
      ["flow:f1", "Triage"],
      ["flow-run:f1", "Run Triage"],
    ]);
    commands[0]!.run();
    commands[1]!.run();
    expect(open.mock.calls).toEqual([
      [["/flows", "f1", "edit"], undefined],
      [["/flows"], { run: "f1" }],
    ]);
    expect(flowCommands([], open)).toEqual([]);
  });
});

describe("suiteCommands", () => {
  const suite = (id: string, serverId: string) => ({ id, serverId, name: "Smoke" }) as TestSuite;

  it("opens the suite with its server and shows the name of the server", () => {
    const open = vi.fn();
    const [command] = suiteCommands([suite("s1", "b")], SERVERS, open);

    expect(command).toMatchObject({
      id: "suite:s1",
      title: "Smoke",
      detail: "Beta",
      keywords: ["Beta"],
    });
    command!.run();
    expect(open).toHaveBeenCalledWith(["/suites"], { server: "b", suite: "s1" });
  });

  it("leaves out a suite of a deleted server", () => {
    expect(suiteCommands([suite("s1", "gone")], SERVERS, vi.fn())).toEqual([]);
  });
});

describe("diffCommands", () => {
  const registered = (commands: ReturnType<typeof serverCommands>) =>
    new Map(commands.map((command) => [command.id, command]));

  it("adds, replaces renamed and removes gone entries, and keeps the unchanged", () => {
    const before = serverCommands(
      [server("a", "Alpha"), server("b", "Beta"), server("c", "C")],
      vi.fn(),
    );
    const after = serverCommands(
      [server("a", "Alpha"), server("b", "Better"), server("d", "D")],
      vi.fn(),
    );

    const diff = diffCommands(registered(before), after);

    expect(diff.add.map(({ id }) => id)).toEqual(["server:d"]);
    expect(diff.replace.map(({ title }) => title)).toEqual(["Better"]);
    expect(diff.remove).toEqual(["server:c"]);
  });

  it("replaces a request that calls another tool now", () => {
    const of = (toolName: string) =>
      requestCommands([request({ toolName })], FOLDERS, SERVERS, vi.fn());

    expect(diffCommands(registered(of("echo")), of("add")).replace).toHaveLength(1);
  });

  it("takes one of two entries with the same id", () => {
    const twice = serverCommands([server("a", "One"), server("a", "Two")], vi.fn());

    expect(diffCommands(new Map(), twice).add.map(({ title }) => title)).toEqual(["Two"]);
  });
});

describe("recent commands", () => {
  const stored = (value: string) => memoryStore({ "mcp-studio.palette.recent": value });

  it("reads what was written", () => {
    const store = memoryStore();
    writeRecent(store, ["page:flows", "action:theme"]);

    expect(readRecent(store)).toEqual(["page:flows", "action:theme"]);
  });

  it("is empty when nothing or no list of strings is stored", () => {
    expect(readRecent(memoryStore())).toEqual([]);
    for (const value of ["{not json", "null", '"page:flows"', '{"a":"b"}', '["page:flows",1]']) {
      expect(readRecent(stored(value)), value).toEqual([]);
    }
  });

  it("lists a repeated id once", () => {
    expect(readRecent(stored('["page:flows","page:mocks","page:flows"]'))).toEqual([
      "page:flows",
      "page:mocks",
    ]);
  });
});

describe("stored shortcuts", () => {
  const KEY = "mcp-studio.shortcuts";

  it("reads back the changed and the removed keys", () => {
    const store = memoryStore();

    writeShortcuts(store, { "page:flows": "Mod+Shift+F", "palette:open": "" });

    expect(readShortcuts(store)).toEqual({ "page:flows": "Mod+Shift+F", "palette:open": "" });
  });

  it.each(["{not json", "null", '["Mod+J"]', '"Mod+J"'])("gives the defaults for %s", (value) => {
    expect(readShortcuts(memoryStore({ [KEY]: value }))).toEqual({});
  });

  it("drops the entries that are no text", () => {
    const store = memoryStore({ [KEY]: '{"page:flows":1,"page:mocks":"Alt+M"}' });

    expect(readShortcuts(store)).toEqual({ "page:mocks": "Alt+M" });
  });
});

describe("connectionCommands", () => {
  const servers = [{ id: "s1", name: "Demo" } as ServerDefinition];

  function connection(state: ConnectionState, busy = false) {
    return {
      stateOf: () => state,
      busy: () => busy,
      connect: vi.fn(async () => undefined),
      disconnect: vi.fn(async () => undefined),
    };
  }

  const listed = (state: ConnectionState, busy = false) =>
    connectionCommands(servers, connection(state, busy))
      .filter((command) => command.enabled!())
      .map(({ id, title }) => [id, title]);

  it.each([
    ["disconnected", [["connect:s1", "Connect Demo"]]],
    ["error", [["connect:s1", "Connect Demo"]]],
    ["connected", [["disconnect:s1", "Disconnect Demo"]]],
    ["connecting", []],
  ] as const)("lists for a server that is %s what fits", (state, entries) => {
    expect(listed(state)).toEqual(entries);
  });

  it.each(["disconnected", "error", "connected"] as const)(
    "lists nothing for a busy server that is %s",
    (state) => {
      expect(listed(state, true)).toEqual([]);
    },
  );

  it("connects and disconnects the server of the entry", () => {
    const actions = connection("disconnected");
    const [connect, disconnect] = connectionCommands(servers, actions);

    void connect.run();
    void disconnect.run();

    expect(actions.connect.mock.calls).toEqual([["s1"]]);
    expect(actions.disconnect.mock.calls).toEqual([["s1"]]);
  });
});
