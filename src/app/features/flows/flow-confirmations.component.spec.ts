import { TestBed, type ComponentFixture } from "@angular/core/testing";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ConfirmEvent, RunEvent } from "../../core/bindings";
import {
  layOutForFocus,
  onlyDialog,
  openDialogs,
  settleDialogs,
  tryToDismiss,
} from "../../../testing/dialogs";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, textOf } from "../../../testing/screen";
import { FlowConfirmations } from "./flow-confirmations";

function question(id: string, runId = "run-1"): ConfirmEvent {
  return {
    id,
    request: {
      runId,
      stepId: `step-${id}`,
      server: "weather",
      tool: "forecast",
      arguments: { city: "Berlin" },
    },
  };
}

async function render() {
  const ipc = fakeIpc({ flowConfirm: undefined });
  TestBed.configureTestingModule({ providers: ipc.providers });
  const fixture: ComponentFixture<FlowConfirmations> = TestBed.createComponent(FlowConfirmations);
  await settleDialogs(fixture);
  const ask = async (...events: ConfirmEvent[]) => {
    for (const event of events) ipc.emit("flow://confirm", event);
    await settleDialogs(fixture);
  };
  const click = async (label: string) => {
    button(onlyDialog(), label).click();
    await settleDialogs(fixture);
  };
  const answers = () => ipc.calls.map((call) => call.args);
  return { ipc, fixture, ask, click, answers };
}

beforeEach(layOutForFocus);
afterEach(() => vi.restoreAllMocks());

describe("FlowConfirmations", () => {
  it("shows the call with the focus on Deny and no close button", async () => {
    const { ask } = await render();

    await ask(question("a"));

    const dialog = onlyDialog();
    expect(textOf(dialog)).toContain("Allow this tool call?");
    expect(textOf(dialog)).toContain("step-a");
    expect(textOf(dialog)).toContain("Berlin");
    expect(document.activeElement).toBe(button(dialog, "Deny"));
    expect(dialog.querySelector('[aria-label="Close"]')).toBeNull();
  });

  it("is neither closed nor answered by Escape or a click beside it", async () => {
    const { fixture, ask, answers } = await render();
    await ask(question("a"));
    const dialog = onlyDialog();

    await tryToDismiss(fixture);

    expect(onlyDialog()).toBe(dialog);
    expect(answers()).toEqual([]);
  });

  it.each([
    ["Deny", "deny"],
    ["Allow once", "allow"],
    ["Always allow this tool", "allow_tool"],
    ["Always allow weather", "allow_server"],
  ])("answers one question for one click on %s", async (label, decision) => {
    const { ask, click, answers } = await render();
    await ask(question("a"), question("b"));

    await click(label);

    expect(answers()).toEqual([["a", decision]]);
    expect(textOf(onlyDialog())).toContain("step-b");
  });

  it("starts the next question on Deny, not on the button clicked before", async () => {
    const { ask, click } = await render();
    await ask(question("a"), question("b"));
    button(onlyDialog(), "Allow once").focus();

    await click("Allow once");

    expect(document.activeElement).toBe(button(onlyDialog(), "Deny"));
  });

  it("drops the questions of a run that has ended, without answering them", async () => {
    const { ipc, fixture, ask, answers } = await render();
    await ask(question("a"), question("b", "run-2"), question("c"));

    const ended: RunEvent = {
      type: "run_finished",
      runId: "run-1",
      status: "failed",
      outputs: {},
      error: null,
    };
    ipc.emit("flow://event", ended);
    await settleDialogs(fixture);

    expect(textOf(onlyDialog())).toContain("step-b");
    expect(textOf(onlyDialog())).not.toContain("more waiting");
    expect(answers()).toEqual([]);
  });

  it("opens again when a navigation closes it", async () => {
    const { fixture, ask, answers } = await render();
    await ask(question("a"));

    window.dispatchEvent(new PopStateEvent("popstate"));
    await settleDialogs(fixture);

    expect(textOf(onlyDialog())).toContain("step-a");
    expect(answers()).toEqual([]);
  });

  it("closes without an answer when the component goes away", async () => {
    const { fixture, ask, answers } = await render();
    await ask(question("a"));

    fixture.destroy();

    expect(openDialogs()).toEqual([]);
    expect(answers()).toEqual([]);
  });
});
