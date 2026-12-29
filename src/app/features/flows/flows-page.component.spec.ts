import { TestBed } from "@angular/core/testing";
import { provideRouter, Router } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import { DEMO_NOW, FLOW, FLOW_ID } from "../../../testing/sample-data";
import { fakeIpc, type CannedAnswers } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { ToastService } from "../../core/toast.service";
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

  describe("a link to the run panel", () => {
    const record = (id: string, name: string) => ({
      id,
      flow: { ...FLOW, name },
      updatedAt: DEMO_NOW,
    });

    async function open(run: string, answers: CannedAnswers = {}) {
      const ipc = fakeIpc({
        flowList: [record("a", "Alpha"), record("b", "Beta")],
        toolPolicyGet: { allow: [] },
        flowRunList: [],
        ...answers,
      });
      TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
      const navigate = vi.spyOn(TestBed.inject(Router), "navigate").mockResolvedValue(true);
      const fixture = TestBed.createComponent(FlowsPage);
      const link = async (id: string | undefined) => {
        fixture.componentRef.setInput("run", id);
        await settle(fixture);
      };
      await link(run);
      const page = fixture.nativeElement as HTMLElement;
      const panel = () => page.querySelector("app-flow-run h3")?.textContent?.trim();
      const toasts = () =>
        TestBed.inject(ToastService)
          .toasts()
          .map((t) => t.message);
      return { ipc, navigate, link, panel, toasts };
    }

    it("opens the panel, removes the parameter and follows the next link", async () => {
      const { ipc, navigate, link, panel } = await open("a");

      expect(panel()).toBe("Run Alpha");
      expect(navigate).toHaveBeenCalledWith([], {
        queryParams: { run: null },
        queryParamsHandling: "merge",
        replaceUrl: true,
      });
      expect(ipc.calls.filter((c) => c.command === "flowList")).toHaveLength(1);

      await link(undefined);
      await link("b");
      expect(panel()).toBe("Run Beta");
      // The panel of another flow is a new one, with its own earlier runs.
      expect(ipc.calls.filter((c) => c.command === "flowRunList").map((c) => c.args[0])).toEqual([
        "a",
        "b",
      ]);
      expect(ipc.calls.filter((c) => c.command === "flowRunStart")).toEqual([]);
    });

    it("says that a flow does not exist", async () => {
      const { panel, toasts, navigate } = await open("gone");

      expect(panel()).toBeUndefined();
      expect(toasts()).toEqual(["This flow does not exist"]);
      expect(navigate).toHaveBeenCalledOnce();
    });

    it("only says that the flows could not be read when that fails", async () => {
      const { toasts, navigate } = await open("a", {
        flowList: () => Promise.reject(new Error("no")),
      });

      expect(toasts()).toEqual(["Could not load the flows"]);
      expect(navigate).toHaveBeenCalledOnce();
    });
  });
});
