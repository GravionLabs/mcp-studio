import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import type { DefinitionChanges } from "../../core/bindings";
import { SERVERS, WEATHER } from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { settle, textOf } from "../../../testing/screen";
import { Sidebar } from "./sidebar";

describe("Sidebar", () => {
  it("marks the server whose tool definitions changed, also when that happens later", async () => {
    let pending: DefinitionChanges[] = [];
    const ipc = fakeIpc({
      serverList: SERVERS,
      environmentList: [],
      proxySetEnvironment: undefined,
      collectionsTree: { collections: [], requests: [] },
      toolDefinitionChanges: () => pending,
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    const fixture = TestBed.createComponent(Sidebar);
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);
    expect(page.querySelector(".changed")).toBeNull();

    pending = [{ serverId: WEATHER, shown: "{}", tools: [] }];
    ipc.emit("mcp://tool-definitions", { serverId: WEATHER });
    await settle(fixture);

    const marked = page.querySelectorAll(".changed");
    expect(marked).toHaveLength(1);
    expect(marked[0].getAttribute("title")).toBe("Definitions changed");
    expect(textOf(marked[0].closest("a")!)).toContain("Weather");
    expect(ipc.unanswered).toEqual([]);
  });
});
