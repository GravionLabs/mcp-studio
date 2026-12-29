import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { HxConfirmationService } from "@gravionlabs/helix-ui";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import type { ClientEntry, RoutePreview } from "../../core/bindings";
import { ClientsPage } from "./clients-page";

const entry = (over: Partial<ClientEntry> = {}): ClientEntry => ({
  client: "Claude Desktop",
  path: "/home/u/claude.json",
  pointer: "/mcpServers/weather",
  name: "weather",
  origin: "top level",
  kind: "stdio",
  summary: "npx weather",
  routed: false,
  routeId: null,
  unsupported: null,
  ...over,
});

const preview: RoutePreview = {
  client: "Claude Desktop",
  path: "/home/u/claude.json",
  before: '{ "command": "npx" }',
  after: '{ "command": "mcp-studio" }',
  secrets: [],
  existingServer: null,
  backupDir: "/home/u/backup",
};

const found = (...entries: ClientEntry[]): CannedAnswers => ({
  clientEntries: { entries, unreadable: [] },
});

async function show(canned: CannedAnswers) {
  const ipc = fakeIpc({ serverList: [], ...canned });
  TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
  const fixture = TestBed.createComponent(ClientsPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const press = async (label: string) => {
    button(page, label).click();
    await settle(fixture);
  };
  const writes = () =>
    ipc.calls.map((call) => call.command).filter((name) => /^client(Route|Unroute)$/.test(name));
  return { ipc, page, press, writes };
}

describe("ClientsPage", () => {
  it("shows the file before and after a change and writes nothing until it is confirmed", async () => {
    const { page, press, writes } = await show({
      ...found(entry()),
      clientRoutePreview: preview,
      clientRoute: { routeId: "r1", serverName: "weather", backupPath: "/b", secretsMoved: 0 },
    });

    await press("Route through MCP Studio…");

    const region = page.querySelector('[aria-label="Route preview"]')!;
    expect(Array.from(region.querySelectorAll("pre"), (pre) => pre.textContent)).toEqual([
      preview.before,
      preview.after,
    ]);
    expect(writes()).toEqual([]);

    await press("Cancel");

    expect(page.querySelector('[aria-label="Route preview"]')).toBeNull();
    expect(writes()).toEqual([]);

    await press("Route through MCP Studio…");
    await press("Route through MCP Studio");

    expect(writes()).toEqual(["clientRoute"]);
  });

  it("restores a routed entry", async () => {
    const { ipc, press } = await show({
      ...found(entry({ routed: true, routeId: "r1" })),
      clientUnroute: { restored: true, conflict: null },
    });

    await press("Restore");

    expect(ipc.calls.find((call) => call.command === "clientUnroute")?.args).toEqual(["r1", false]);
  });

  it("forces a restore over a changed entry only after the user agrees", async () => {
    const confirm = vi.fn().mockResolvedValue(false);
    const { ipc, press } = await show({
      ...found(entry({ routed: true, routeId: "r1" })),
      clientUnroute: { restored: false, conflict: "The entry was changed." },
    });
    vi.spyOn(TestBed.inject(HxConfirmationService), "confirmAsync").mockImplementation(confirm);
    const forced = () =>
      ipc.calls.filter((call) => call.command === "clientUnroute").map((call) => call.args[1]);

    await press("Restore");
    expect(forced()).toEqual([false]);

    confirm.mockResolvedValue(true);
    await press("Restore");
    expect(forced()).toEqual([false, false, true]);
  });

  it("offers the import when no client has a server", async () => {
    const { page } = await show(found());

    const empty = page.querySelector("hx-empty-state")!;
    expect(textOf(empty)).toContain("No client configuration with servers was found.");
    expect(empty.querySelector("a")?.getAttribute("href")).toBe("/servers/import");
  });

  it("names a file that could not be read instead of saying there is none", async () => {
    const { page } = await show({
      clientEntries: {
        entries: [],
        unreadable: [{ client: "VS Code", path: "/p", reason: "not valid JSON" }],
      },
    });

    expect(textOf(page.querySelector('[role="alert"]')!)).toBe(
      "VS Code was not read: not valid JSON",
    );
    expect(page.querySelector("hx-empty-state")).toBeNull();
  });
});
