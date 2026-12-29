import { describe, expect, it, vi } from "vitest";
import { memoryStore } from "../../core/storage";
import { fixedCommands, readRecent, writeRecent } from "./commands.model";

function deps(open = false) {
  return {
    navigate: vi.fn(),
    toggleTheme: vi.fn(),
    toggleInspector: vi.fn(),
    palette: { isOpen: () => open, open: vi.fn() },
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
      ["action:theme", "Toggle light and dark theme"],
      ["action:inspector", "Show or hide the inspector"],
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
    ]);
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
