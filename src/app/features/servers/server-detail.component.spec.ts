import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import {
  PROMPTS,
  RESOURCES,
  RESOURCE_TEMPLATES,
  SERVERS,
  TOOLS,
  WEATHER,
} from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { ConnectionStatusService } from "../../core/connection-status.service";
import { DefinitionChangesStore } from "./definition-changes.store";
import { ServerDetail } from "./server-detail";
import { ServersStore } from "./servers.store";

describe("ServerDetail", () => {
  it("shows a connected server with its tools, logs and settings", async () => {
    const ipc = fakeIpc({
      serverList: SERVERS,
      serverLogs: [
        { serverId: WEATHER, source: "studio", level: "info", line: "Connected", ts: 0 },
      ],
      serverDetails: {
        protocolVersion: "2025-11-25",
        requestedProtocolVersion: null,
        name: "Weather",
        version: "1.4.0",
        instructions: null,
        capabilities: {},
        hasTools: true,
        hasResources: true,
        hasPrompts: true,
        canSubscribe: false,
        hasCompletions: false,
        hasLogging: false,
      },
      toolsList: TOOLS[WEATHER],
      resourcesList: RESOURCES[WEATHER],
      resourceTemplatesList: RESOURCE_TEMPLATES[WEATHER],
      promptsList: PROMPTS[WEATHER],
      sessionState: { subscriptions: [], logLevel: null },
      serverDisconnect: undefined,
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    await TestBed.inject(ServersStore).load();
    TestBed.inject(ConnectionStatusService).update({ serverId: WEATHER, state: "connected" });

    const fixture = TestBed.createComponent(ServerDetail);
    fixture.componentRef.setInput("id", WEATHER);
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    expect(textOf(page.querySelector("h2")!)).toBe("Weather");
    expect(textOf(page.querySelector(".state")!)).toBe("connected");
    expect(button(page, "Edit").getAttribute("href")).toBe(`/servers/${WEATHER}/edit`);
    expect(button(page, "Delete")).toBeTruthy();
    expect(textOf(page)).toContain("Get forecast");
    expect(button(page, "Logs 1")).toBeTruthy();

    button(page, "Baseline").click();
    await settle(fixture);
    expect(button(page, "Save baseline…")).toBeTruthy();
    expect(button(page, "Compare with baseline…")).toBeTruthy();

    button(page, "Settings").click();
    await settle(fixture);
    expect(textOf(page.querySelector("dl")!)).toContain("URLhttps://weather.example.com/mcp");

    button(page, "Disconnect").click();
    await settle(fixture);
    expect(ipc.calls).toContainEqual({ command: "serverDisconnect", args: [WEATHER] });
    expect(ipc.unanswered).toEqual([]);
  });

  it("shows changed definitions as text until they are marked as seen", async () => {
    const changes = {
      serverId: WEATHER,
      shown: '{"forecast":"new"}',
      tools: [
        {
          name: "forecast",
          kind: "changed" as const,
          before: { description: "Forecast" },
          after: { description: "<img src=x> Forecast" },
        },
      ],
    };
    let pending = [changes];
    const ipc = fakeIpc({
      serverList: SERVERS,
      serverLogs: [],
      toolDefinitionChanges: () => pending,
      toolDefinitionsSeen: () => {
        pending = [];
      },
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    await TestBed.inject(ServersStore).load();
    await TestBed.inject(DefinitionChangesStore).start();

    const fixture = TestBed.createComponent(ServerDetail);
    fixture.componentRef.setInput("id", WEATHER);
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    const notice = page.querySelector(".definitions")!;
    expect(textOf(notice)).toContain("Definitions changed");
    expect(textOf(notice)).toContain("forecast — changed");
    expect(textOf(notice)).toContain("<img src=x> Forecast");
    expect(notice.querySelector("img")).toBeNull();

    button(page, "Seen").click();
    await settle(fixture);
    expect(ipc.calls).toContainEqual({
      command: "toolDefinitionsSeen",
      args: [WEATHER, changes.shown],
    });
    expect(page.querySelector(".definitions")).toBeNull();
    expect(ipc.unanswered).toEqual([]);
  });
});
