import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { DEMO_NOW, FLOW, FLOW_ID } from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { FlowsPage } from "./flows-page";

describe("FlowsPage", () => {
  it("lists the flows and the allowed tools and opens the run panel of a flow", async () => {
    const ipc = fakeIpc({
      flowList: [{ id: FLOW_ID, flow: FLOW, updatedAt: DEMO_NOW }],
      toolPolicyGet: { allow: ["Weather/get_forecast"] },
      flowRunList: [],
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });

    const fixture = TestBed.createComponent(FlowsPage);
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    expect(textOf(page.querySelector("h2")!)).toBe("Flows");
    expect(textOf(page.querySelector(".item .name")!)).toBe(FLOW.name);
    expect(button(page, "Edit").getAttribute("href")).toBe(`/flows/${FLOW_ID}/edit`);
    expect(textOf(page.querySelector(".allowed")!)).toBe("Weather/get_forecast Remove");
    expect(button(page, "Create").hasAttribute("disabled")).toBe(true);
    expect(page.querySelector("app-flow-run")).toBeNull();

    button(page, "Run…").click();
    await settle(fixture);
    expect(textOf(page.querySelector("app-flow-run")!)).toContain(FLOW.name);
    expect(button(page, "Hide run")).toBeTruthy();
    expect(ipc.unanswered).toEqual([]);
  });

  it("removes an allowed tool and saves the remaining ones", async () => {
    const ipc = fakeIpc({
      flowList: [],
      toolPolicyGet: { allow: ["github", "Weather/get_forecast"] },
      toolPolicySet: (policy) => policy,
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    const fixture = TestBed.createComponent(FlowsPage);
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    button(page, "Remove").click();
    await settle(fixture);

    expect(ipc.calls).toContainEqual({
      command: "toolPolicySet",
      args: [{ allow: ["Weather/get_forecast"] }],
    });
    expect(textOf(page.querySelector(".allowed")!)).toBe("Weather/get_forecast Remove");
  });

  it("keeps the actions of a listed flow in the tab order", async () => {
    const ipc = fakeIpc({
      flowList: [{ id: FLOW_ID, flow: FLOW, updatedAt: DEMO_NOW }],
      toolPolicyGet: { allow: [] },
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    const fixture = TestBed.createComponent(FlowsPage);
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    for (const label of ["Edit", "Run…", "Export YAML…", "Delete"]) {
      expect(button(page, label).getAttribute("tabindex")).not.toBe("-1");
    }
  });
});
