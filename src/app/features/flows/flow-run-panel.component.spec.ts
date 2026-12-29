import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import type { FlowRecord, RunEvent } from "../../core/bindings";
import { DEMO_NOW, FLOW, FLOW_ID } from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, field, settle, textOf, type } from "../../../testing/screen";
import { FlowRunPanel } from "./flow-run-panel";

const RECORD: FlowRecord = {
  id: FLOW_ID,
  updatedAt: DEMO_NOW,
  flow: {
    ...FLOW,
    steps: [{ id: "input", type: "input", inputs: { city: { type: "string" } } }],
  },
};

async function render() {
  const ipc = fakeIpc({ flowRunList: [], flowRunStart: undefined });
  TestBed.configureTestingModule({ providers: ipc.providers });
  const fixture = TestBed.createComponent(FlowRunPanel);
  fixture.componentRef.setInput("record", RECORD);
  await settle(fixture);
  return { ipc, fixture, panel: fixture.nativeElement as HTMLElement };
}

function started(ipc: ReturnType<typeof fakeIpc>) {
  return ipc.calls
    .filter((call) => call.command === "flowRunStart")
    .map((call) => call.args[0] as { runId: string; inputs: unknown });
}

describe("FlowRunPanel", () => {
  it("names a missing input and does not start the run", async () => {
    const { ipc, fixture, panel } = await render();

    button(panel, "Run").click();
    await settle(fixture);

    expect(textOf(panel)).toContain("Enter a value");
    expect(field(panel, "city (string)").getAttribute("aria-invalid")).toBe("true");
    expect(started(ipc)).toEqual([]);
  });

  it("starts the run with what was typed and shows the state of a step", async () => {
    const { ipc, fixture, panel } = await render();

    type(field(panel, "city (string)"), "Berlin");
    button(panel, "Run").click();
    await settle(fixture);

    const [run] = started(ipc);
    expect(run!.inputs).toEqual({ city: "Berlin" });
    expect(button(panel, "Run").hasAttribute("disabled")).toBe(true);

    const events: RunEvent[] = [
      { type: "step_started", runId: run!.runId, stepId: "forecast", kind: "tool" },
      {
        type: "step_finished",
        runId: run!.runId,
        stepId: "forecast",
        status: "failed",
        error: "Server is not connected",
      },
    ];
    for (const event of events) ipc.emit("flow://event", event);
    await settle(fixture);

    const steps = panel.querySelector('hx-list[aria-label="Steps"]')!;
    expect(textOf(steps.querySelector("hx-tag")!)).toBe("failed");
    expect(textOf(steps)).toContain("Server is not connected");
  });
});
