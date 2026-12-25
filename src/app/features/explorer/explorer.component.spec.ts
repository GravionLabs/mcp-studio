import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import type { ResourceInfo, ToolInfo } from "../../core/bindings";
import {
  PROMPTS,
  RESOURCES,
  RESOURCE_TEMPLATES,
  TOOLS,
  WEATHER,
} from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf, type } from "../../../testing/screen";
import { Explorer } from "./explorer";

describe("Explorer", () => {
  it("lists what the server offers and shows the selected tool", async () => {
    const ipc = fakeIpc({
      serverDetails: {
        protocolVersion: "2025-11-25",
        requestedProtocolVersion: "2025-06-18",
        name: "Weather",
        version: "1.4.0",
        instructions: "Sample server.",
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
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });

    const fixture = TestBed.createComponent(Explorer);
    fixture.componentRef.setInput("serverId", WEATHER);
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);
    const rows = () => Array.from(page.querySelectorAll(".list .name"), textOf);

    expect(textOf(page.querySelector(".meta")!)).toContain(
      "Weather 1.4.0 · protocol 2025-11-25 · session (chosen: 2025-06-18)",
    );
    expect(button(page, "Tools 3")).toBeTruthy();
    expect(rows()).toEqual(["Get forecast", "Get alerts", "convert"]);
    expect(textOf(page.querySelector(".detail")!)).toBe("Select an item to see its details.");

    type(page.querySelector<HTMLInputElement>("input[type=search]")!, "alert");
    await settle(fixture);
    expect(rows()).toEqual(["Get alerts"]);

    page.querySelector<HTMLElement>(".list button")!.click();
    await settle(fixture);
    expect(textOf(page.querySelector(".detail h3")!)).toBe("Get alerts");
    expect(textOf(page.querySelector(".detail tbody")!)).toContain("region *stringRegion code");
    expect(button(page, "Open in playground").getAttribute("href")).toBe(
      `/servers/${WEATHER}/tools/get_alerts`,
    );
    expect(ipc.unanswered).toEqual([]);
  });

  it("marks a tool with a UI and says who may call it", async () => {
    const { page, fixture } = await open([
      tool("plain"),
      tool("new", { resourceUri: "ui://a/new", visibility: ["model", "app"] }),
      tool("app-only", { resourceUri: "ui://a/app", visibility: ["app"] }),
      tool("old", { resourceUri: "ui://a/old", visibility: ["model", "app"], deprecated: true }),
      tool("web", {
        resourceUri: "https://example.com",
        visibility: ["model", "app"],
        problem: "the address does not start with ui://",
      }),
    ]);
    const detail = async (name: string) => {
      const row = Array.from(page.querySelectorAll<HTMLElement>(".list button")).find(
        (b) => textOf(b.querySelector(".name")!).split(" ")[0] === name,
      )!;
      row.click();
      await settle(fixture);
      return textOf(page.querySelector(".detail")!);
    };

    expect(Array.from(page.querySelectorAll(".list .name"), textOf)).toEqual([
      "plain",
      "new UI",
      "app-only UI",
      "old UI",
      "web",
    ]);
    expect(await detail("plain")).not.toContain("User interface");
    const current = await detail("new");
    expect(current).toContain("ui://a/new");
    expect(current).toContain("Visible to: model, app");
    expect(current).not.toContain("deprecated");
    expect(await detail("app-only")).toContain("Visible to: app");
    expect(await detail("old")).toContain("deprecated key");
    expect(await detail("web")).toContain(
      "No UI: https://example.com cannot be used, because the address does not start with ui://.",
    );
  });

  it("lists every ui:// resource once, with its tools, and reads it as text", async () => {
    const ui = (resourceUri: string) => ({ resourceUri, visibility: ["model", "app"] });
    const { page, fixture, ipc } = await open(
      [
        tool("first", ui("ui://a/hidden")),
        tool("second", ui("ui://a/hidden")),
        tool("third", ui("ui://a/listed")),
        tool("broken", { ...ui("https://example.com"), problem: "not a UI address" }),
      ],
      [{ uri: "ui://a/listed", name: "listed" }],
    );

    button(page, "Resources 2").click();
    await settle(fixture);
    const rows = () => Array.from(page.querySelectorAll<HTMLElement>(".list button"));
    expect(rows().map((r) => textOf(r.querySelector(".sub")!))).toEqual([
      "ui://a/listed",
      "ui://a/hidden",
    ]);

    rows()[0]!.click();
    await settle(fixture);
    expect(textOf(page.querySelector(".detail .used-by")!)).toBe("Used by: third");

    rows()[1]!.click();
    await settle(fixture);
    expect(textOf(page.querySelector(".detail")!)).toContain("does not list this resource");
    expect(textOf(page.querySelector(".detail .used-by")!)).toBe("Used by: first, second");
    button(page, "Read").click();
    await settle(fixture);
    expect(ipc.calls.filter((c) => c.command === "resourceRead").map((c) => c.args)).toEqual([
      [WEATHER, "ui://a/hidden"],
    ]);
    expect(textOf(page.querySelector("app-result-view")!)).toContain("<p>Dashboard</p>");
  });
});

function tool(name: string, ui?: ToolInfo["ui"]): ToolInfo {
  return { name, ui: ui ?? null };
}

async function open(tools: ToolInfo[], resources: ResourceInfo[] = []) {
  const ipc = fakeIpc({
    serverDetails: {
      protocolVersion: "2025-11-25",
      requestedProtocolVersion: null,
      name: "Weather",
      version: "1.0.0",
      instructions: null,
      capabilities: {},
      hasTools: true,
      hasResources: true,
      hasPrompts: false,
      canSubscribe: false,
      hasCompletions: false,
      hasLogging: false,
    },
    toolsList: tools,
    resourcesList: resources,
    resourceTemplatesList: [],
    promptsList: [],
    sessionState: { subscriptions: [], logLevel: null },
    resourceRead: {
      contents: [
        { uri: "ui://a/hidden", mimeType: "text/html;profile=mcp-app", text: "<p>Dashboard</p>" },
      ],
    },
  });
  TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
  const fixture = TestBed.createComponent(Explorer);
  fixture.componentRef.setInput("serverId", WEATHER);
  await settle(fixture);
  return { ipc, fixture, page: fixture.nativeElement as HTMLElement };
}
