import { type ComponentFixture, TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import type { Completions, ResourceInfo, ToolInfo } from "../../core/bindings";
import {
  PROMPTS,
  RESOURCES,
  RESOURCE_TEMPLATES,
  TOOLS,
  WEATHER,
} from "../../../testing/sample-data";
import { type CannedAnswers, type FakeIpc, fakeIpc } from "../../../testing/fake-ipc";
import { button, field, settle, textOf, type } from "../../../testing/screen";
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
    expect(tabs(page)).toEqual(["Tools 3", "Resources 2", "Prompts 1"]);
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

    tab(page, "Resources 2").click();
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

  it("switches sections by tab and walks the rows with the arrow keys", async () => {
    const { page, fixture } = await open([tool("first"), tool("second"), tool("third")]);
    const rows = () => Array.from(page.querySelectorAll<HTMLButtonElement>(".list button"));
    // The key manager of the CDK reads `keyCode`.
    const press = (key: string, keyCode: number) =>
      document.activeElement!.dispatchEvent(
        new KeyboardEvent("keydown", { key, keyCode, bubbles: true }),
      );
    document.body.append(page);

    rows()[0]!.focus();
    press("ArrowDown", 40);
    expect(document.activeElement).toBe(rows()[1]);
    press("End", 35);
    expect(document.activeElement).toBe(rows()[2]);
    press("ArrowUp", 38);
    expect(document.activeElement).toBe(rows()[1]);

    rows()[1]!.click();
    type(page.querySelector<HTMLInputElement>("input[type=search]")!, "second");
    await settle(fixture);
    expect(rows().map((r) => r.getAttribute("aria-pressed"))).toEqual(["true"]);

    // The tab that is shown already clears filter and selection, as the old button did.
    tab(page, "Tools 3").click();
    await settle(fixture);
    expect(rows()).toHaveLength(3);
    expect(textOf(page.querySelector(".detail")!)).toBe("Select an item to see its details.");

    tab(page, "Prompts 0").click();
    await settle(fixture);
    expect(textOf(page.querySelector(".list")!)).toBe("No prompts.");
    page.remove();
  });

  it("takes free text in a prompt argument and offers what the server suggests", async () => {
    const { page, fixture, ipc, input } = await openPrompt(
      (_server, _target, _argument, value) => ({
        values: [`${value}lin`, `${value}gen`],
        total: null,
        hasMore: false,
      }),
    );

    type(input, "Ber");
    await pause(fixture, 100);
    expect(suggestionCalls(ipc)).toEqual([]);
    await pause(fixture, 200);
    expect(options()).toEqual(["Berlin", "Bergen"]);

    type(input, "Atlantis");
    await settle(fixture);
    button(page, "Get prompt").click();
    await settle(fixture);
    expect(ipc.calls.find((c) => c.command === "promptGet")!.args).toEqual([
      WEATHER,
      "trip",
      { city: "Atlantis" },
    ]);
  });

  it("drops a late answer to an older text", async () => {
    const answers = new Map<string, (values: string[]) => void>();
    const { fixture, input } = await openPrompt(
      (_server, _target, _argument, value) =>
        new Promise<Completions>((resolve) =>
          answers.set(value, (values) => resolve({ values, total: null, hasMore: false })),
        ),
    );

    type(input, "B");
    await pause(fixture, 300);
    type(input, "Be");
    await pause(fixture, 300);
    answers.get("Be")!(["Berlin"]);
    await settle(fixture);
    answers.get("B")!(["Boston"]);
    await settle(fixture);

    expect(options()).toEqual(["Berlin"]);
  });
});

/** The labels of the section tabs. */
function tabs(page: HTMLElement): string[] {
  return Array.from(page.querySelectorAll("[role=tab]"), textOf);
}

function tab(page: HTMLElement, label: string): HTMLElement {
  return Array.from(page.querySelectorAll<HTMLElement>("[role=tab]")).find(
    (element) => textOf(element) === label,
  )!;
}

/** Lets real time pass, for the wait of the suggestions. */
async function pause(fixture: ComponentFixture<unknown>, ms: number): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, ms));
  await settle(fixture);
}

/** The suggestions of the open field; the panel is an overlay outside the component. */
function options(): string[] {
  return Array.from(document.querySelectorAll("[role=option]"), textOf);
}

function suggestionCalls(ipc: FakeIpc) {
  return ipc.calls.filter((c) => c.command === "completionComplete");
}

async function openPrompt(completionComplete: CannedAnswers["completionComplete"]) {
  const ipc = fakeIpc({
    serverDetails: { ...DETAILS, hasPrompts: true, hasCompletions: true },
    toolsList: [],
    resourcesList: [],
    resourceTemplatesList: [],
    promptsList: [{ name: "trip", arguments: [{ name: "city", required: true }] }],
    sessionState: { subscriptions: [], logLevel: null },
    completionComplete,
    promptGet: { messages: [] },
  });
  TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
  const fixture = TestBed.createComponent(Explorer);
  fixture.componentRef.setInput("serverId", WEATHER);
  const page = fixture.nativeElement as HTMLElement;
  await settle(fixture);
  tab(page, "Prompts 1").click();
  await settle(fixture);
  page.querySelector<HTMLElement>(".list button")!.click();
  await settle(fixture);
  return { ipc, fixture, page, input: field(page, "city") };
}

const DETAILS = {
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
};

function tool(name: string, ui?: ToolInfo["ui"]): ToolInfo {
  return { name, ui: ui ?? null };
}

async function open(tools: ToolInfo[], resources: ResourceInfo[] = []) {
  const ipc = fakeIpc({
    serverDetails: DETAILS,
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
