import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { EditorView } from "@codemirror/view";
import { describe, expect, it } from "vitest";
import { SERVERS, TOOLS, WEATHER, forecast } from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, field, settle, textOf, type } from "../../../testing/screen";
import { StudioCommands } from "../commands/studio-commands.service";
import { ServersStore } from "../servers/servers.store";
import { SchemaForm } from "./schema-form";
import { PlaygroundRunner } from "./playground-runner";
import { ToolPlayground } from "./tool-playground";

const DETAILS = {
  protocolVersion: "2025-11-25",
  requestedProtocolVersion: null,
  name: "Weather",
  version: "1.4.0",
  instructions: null,
  capabilities: {},
  hasTools: true,
  hasResources: false,
  hasPrompts: false,
  canSubscribe: false,
  hasCompletions: false,
  hasLogging: false,
};

describe("ToolPlayground", () => {
  it("shows the form of a tool, runs it and shows the result", async () => {
    const ipc = fakeIpc({
      serverList: SERVERS,
      serverDetails: DETAILS,
      toolsList: TOOLS[WEATHER],
      resourcesList: [],
      resourceTemplatesList: [],
      promptsList: [],
      toolCall: (request) => ({
        callId: request.callId,
        result: forecast("Bern"),
        isError: false,
        cancelled: false,
        durationMs: 240,
        outputCheck: {
          status: "violations",
          violations: [{ pointer: "/city", message: '1 is not of type "string"' }],
        },
      }),
      historyList: [],
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    // The form nests itself. The build resolves that; the JIT compiler of the tests only looks for
    // components in a template that imports something, so it has to be told.
    TestBed.overrideComponent(SchemaForm, { add: { imports: [SchemaForm] } });
    await TestBed.inject(ServersStore).load();

    const fixture = TestBed.createComponent(ToolPlayground);
    fixture.componentRef.setInput("id", WEATHER);
    fixture.componentRef.setInput("name", "get_forecast");
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    expect(textOf(page.querySelector("h2")!)).toBe("Get forecast");
    expect(textOf(page.querySelector(".crumb")!)).toBe("Weather / tools");
    expect(field(page, "city").value).toBe("Zurich");
    // Only required properties are filled with their default.
    expect(field(page, "days").value).toBe("");

    type(field(page, "city"), "Bern");
    button(page, "Run").click();
    await settle(fixture);
    expect(ipc.calls.find((c) => c.command === "toolCall")?.args).toEqual([
      expect.objectContaining({ toolName: "get_forecast", arguments: { city: "Bern" } }),
    ]);
    expect(textOf(page.querySelector(".result hx-tag")!)).toBe("ok");
    expect(textOf(page.querySelector(".result .summary")!)).toContain("240 ms");
    expect(textOf(page.querySelector("app-result-view")!)).toContain("Bern");
    expect(textOf(page.querySelector('app-result-view [role="status"]')!)).toBe(
      "Output schema: 1 violation",
    );
    expect(
      textOf(page.querySelector('app-result-view ul[aria-label="Output schema violations"]')!),
    ).toBe('/city: 1 is not of type "string"');
    expect(ipc.unanswered).toEqual([]);
  });

  it("cannot be run without its tool or a ready input, and keeps a newer playground", async () => {
    const ipc = fakeIpc({
      serverList: SERVERS,
      serverDetails: () => new Promise<never>(() => {}),
      toolsList: TOOLS[WEATHER],
      resourcesList: [],
      resourceTemplatesList: [],
      promptsList: [],
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    await TestBed.inject(ServersStore).load();
    const fixture = TestBed.createComponent(ToolPlayground);
    fixture.componentRef.setInput("id", WEATHER);
    fixture.componentRef.setInput("name", "get_forecast");
    await settle(fixture);
    const runner = TestBed.inject(PlaygroundRunner);

    expect(runner.current()?.canRun()).toBe(false);

    const newer = { canRun: () => true, run: () => undefined };
    runner.set(newer);
    fixture.destroy();
    expect(runner.current()).toBe(newer);
  });

  it("names the progress of a running call, with and without a known end", async () => {
    const ipc = fakeIpc({
      serverList: SERVERS,
      serverDetails: DETAILS,
      toolsList: TOOLS[WEATHER],
      resourcesList: [],
      resourceTemplatesList: [],
      promptsList: [],
      // The call never ends, so that it stays running.
      toolCall: () => new Promise<never>(() => {}),
      historyList: [],
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    TestBed.overrideComponent(SchemaForm, { add: { imports: [SchemaForm] } });
    await TestBed.inject(ServersStore).load();

    const fixture = TestBed.createComponent(ToolPlayground);
    fixture.componentRef.setInput("id", WEATHER);
    fixture.componentRef.setInput("name", "get_forecast");
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);
    const runner = TestBed.inject(PlaygroundRunner);
    expect(runner.current()?.canRun()).toBe(true);
    runner.current()!.run();
    await settle(fixture);
    // Asked again while the call runs: no second call.
    expect(runner.current()?.canRun()).toBe(false);
    runner.current()!.run();
    expect(ipc.calls.filter((c) => c.command === "toolCall")).toHaveLength(1);

    const callId = (ipc.calls.find((c) => c.command === "toolCall")!.args[0] as { callId: string })
      .callId;
    const bar = () => page.querySelector('[role="progressbar"]')!;
    ipc.emit("mcp://progress", { callId, progress: 3, total: null, message: "Looking" });
    await settle(fixture);
    expect(bar().getAttribute("aria-label")).toBe("Progress of the call");
    expect(bar().hasAttribute("aria-valuenow")).toBe(false);
    expect(textOf(page.querySelector(".actions")!)).toContain("Looking (3)");

    ipc.emit("mcp://progress", { callId, progress: 1, total: 4, message: null });
    await settle(fixture);
    expect(bar().getAttribute("aria-valuenow")).toBe("25");
    expect(textOf(page.querySelector(".actions")!)).toContain("25%");

    fixture.destroy();
    expect(runner.current()).toBeNull();
  });

  it("keeps Ctrl+Enter from the JSON editor while the call it started runs", async () => {
    const ipc = fakeIpc({
      serverList: SERVERS,
      serverDetails: DETAILS,
      toolsList: TOOLS[WEATHER],
      resourcesList: [],
      resourceTemplatesList: [],
      promptsList: [],
      // The call never ends, so that it stays running.
      toolCall: () => new Promise<never>(() => {}),
      historyList: [],
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    TestBed.overrideComponent(SchemaForm, { add: { imports: [SchemaForm] } });
    await TestBed.inject(ServersStore).load();
    TestBed.inject(StudioCommands);
    const fixture = TestBed.createComponent(ToolPlayground);
    fixture.componentRef.setInput("id", WEATHER);
    fixture.componentRef.setInput("name", "get_forecast");
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);
    [...page.querySelectorAll<HTMLElement>('[role="tab"]')]
      .find((tab) => textOf(tab) === "JSON")!
      .click();
    await settle(fixture);
    const content = page.querySelector<HTMLElement>(".cm-content")!;
    const view = EditorView.findFromDOM(content)!;
    const before = view.state.doc.toString();
    const press = async (repeat: boolean) => {
      content.dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Enter",
          code: "Enter",
          keyCode: 13,
          ctrlKey: true,
          repeat,
          bubbles: true,
          cancelable: true,
        }),
      );
      await settle(fixture);
    };

    await press(false);
    await press(true);
    await press(false);

    expect(ipc.calls.filter((c) => c.command === "toolCall")).toHaveLength(1);
    expect(view.state.doc.toString()).toBe(before);
  });
});
