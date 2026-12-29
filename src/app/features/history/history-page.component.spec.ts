import { TestBed } from "@angular/core/testing";
import { provideRouter, Router } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, field, settle, textOf, type } from "../../../testing/screen";
import type { HistoryEntry, ServerConfig } from "../../core/bindings";
import { KEY_VALUE_STORE, memoryStore } from "../../core/storage";
import { ServersStore } from "../servers/servers.store";
import { HistoryPage } from "./history-page";

const call: HistoryEntry = {
  id: 7,
  serverId: "s1",
  method: "tools/call",
  target: "forecast",
  arguments: { city: "Bonn" },
  isError: true,
  cancelled: false,
  durationMs: 12,
  result: null,
  error: "no such city",
  ts: 0,
};
const server = { id: "s1", name: "weather" } as ServerConfig;

async function show() {
  const ipc = fakeIpc({ serverList: [server], historyList: [call] });
  TestBed.configureTestingModule({
    providers: [
      provideRouter([]),
      ...ipc.providers,
      { provide: KEY_VALUE_STORE, useValue: memoryStore() },
    ],
  });
  await TestBed.inject(ServersStore).load();
  const fixture = TestBed.createComponent(HistoryPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const lastFilter = () =>
    ipc.calls.filter((entry) => entry.command === "historyList").at(-1)?.args[0];
  return { fixture, page, lastFilter };
}

describe("HistoryPage", () => {
  it("combines the server filter with the search and lifts the filter again", async () => {
    const { fixture, page, lastFilter } = await show();

    const chosen = () => textOf(page.querySelector(".hx-select-trigger")!);
    expect(chosen()).toContain("All servers");

    await choose(fixture, page, "Server", "weather");
    type(field(page, "Search"), "bonn");
    await settle(fixture);

    expect(lastFilter()).toEqual({ serverId: "s1", search: "bonn", limit: 200 });

    await choose(fixture, page, "Server", "All servers");

    expect(lastFilter()).toEqual({ serverId: null, search: "bonn", limit: 200 });
    expect(chosen()).toContain("All servers");
  });

  it("opens a call to its details and in the playground", async () => {
    const { fixture, page } = await show();
    const navigate = vi.spyOn(TestBed.inject(Router), "navigate").mockResolvedValue(true);

    button(page, "forecast").click();
    await settle(fixture);

    expect(button(page, "forecast").getAttribute("aria-expanded")).toBe("true");
    expect(textOf(page.querySelector(".details")!)).toContain("no such city");

    button(page, "Open").click();

    expect(navigate).toHaveBeenCalledWith(["/servers", "s1", "tools", "forecast"], {
      queryParams: { history: 7 },
    });
  });
});
