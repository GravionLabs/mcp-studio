import { describe, expect, it, vi } from "vitest";
import { memoryStore } from "../../core/storage";
import {
  fixedCommands,
  readRecent,
  readShortcuts,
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
