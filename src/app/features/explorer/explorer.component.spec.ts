import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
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
});
