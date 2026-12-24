import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { SERVERS, TOOLS, WEATHER, forecast } from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, field, settle, textOf, type } from "../../../testing/screen";
import { ServersStore } from "../servers/servers.store";
import { SchemaForm } from "./schema-form";
import { ToolPlayground } from "./tool-playground";

describe("ToolPlayground", () => {
  it("shows the form of a tool, runs it and shows the result", async () => {
    const ipc = fakeIpc({
      serverList: SERVERS,
      serverDetails: {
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
      },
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
    expect(textOf(page.querySelector(".result .badge")!)).toBe("ok");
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
});
