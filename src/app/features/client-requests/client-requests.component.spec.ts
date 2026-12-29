import { Component } from "@angular/core";
import { TestBed, type ComponentFixture } from "@angular/core/testing";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ClientRequest, ConfirmEvent } from "../../core/bindings";
import {
  layOutForFocus,
  onlyDialog,
  openDialogs,
  settleDialogs,
  tryToDismiss,
} from "../../../testing/dialogs";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, field, textOf, type } from "../../../testing/screen";
import { FlowConfirmations } from "../flows/flow-confirmations";
import { SchemaForm } from "../playground/schema-form";
import { ClientRequests } from "./client-requests";

function sampling(id: string): ClientRequest {
  return {
    id,
    serverId: "server-1",
    kind: "sampling",
    params: { messages: [{ role: "user", content: { type: "text", text: `question ${id}` } }] },
    ts: 0,
  };
}

function elicitation(id: string): ClientRequest {
  return {
    id,
    serverId: "server-1",
    kind: "elicitation",
    params: {
      message: `message ${id}`,
      requestedSchema: {
        properties: { city: { type: "string", default: "Berlin" } },
        required: ["city"],
      },
    },
    ts: 0,
  };
}

/** The two components that ask, as the root component has them. */
@Component({
  imports: [ClientRequests, FlowConfirmations],
  template: `<app-flow-confirmations /><app-client-requests />`,
})
class Both {}

async function render<T>(component: new () => T, pending: ClientRequest[] = []) {
  const ipc = fakeIpc({
    clientRequestsPending: pending,
    clientRequestAnswer: undefined,
    clientRequestSuggest: { text: "a draft", model: "m" },
    flowConfirm: undefined,
  });
  TestBed.configureTestingModule({ providers: ipc.providers });
  // The form renders itself for its fields; compiled just in time it does not know itself.
  TestBed.overrideComponent(SchemaForm, { add: { imports: [SchemaForm] } });
  const fixture: ComponentFixture<T> = TestBed.createComponent(component);
  await settleDialogs(fixture);
  const ask = async (...requests: ClientRequest[]) => {
    for (const request of requests) ipc.emit("mcp://client-request", request);
    await settleDialogs(fixture);
  };
  const click = async (dialog: HTMLElement, label: string) => {
    button(dialog, label).click();
    await settleDialogs(fixture);
  };
  const answers = () =>
    ipc.calls
      .filter((call) => ["clientRequestAnswer", "flowConfirm"].includes(call.command))
      .map((call) => call.args);
  return { ipc, fixture, ask, click, answers };
}

beforeEach(layOutForFocus);
afterEach(() => vi.restoreAllMocks());

describe("ClientRequests", () => {
  it.each([
    ["a sampling request", sampling("a")],
    ["an elicitation", elicitation("a")],
  ])("keeps %s open for Escape and a click beside it", async (_, request) => {
    const { fixture, ask, answers } = await render(ClientRequests);
    await ask(request);
    const dialog = onlyDialog();

    await tryToDismiss(fixture);

    expect(onlyDialog()).toBe(dialog);
    expect(dialog.querySelector('[aria-label="Close"]')).toBeNull();
    expect(answers()).toEqual([]);
  });

  it("starts a sampling request in the answer field and the next one empty", async () => {
    const { fixture, ask, click, answers } = await render(ClientRequests);
    await ask(sampling("a"), sampling("b"));
    const answer = field(onlyDialog(), "Your answer");
    expect(document.activeElement).toBe(answer);

    type(answer, "Sunny");
    await settleDialogs(fixture);
    await click(onlyDialog(), "Send answer");

    expect(answers()).toEqual([["a", { action: "respond", text: "Sunny", model: null }]]);
    expect(textOf(onlyDialog())).toContain("question b");
    expect(field(onlyDialog(), "Your answer").value).toBe("");
    expect(button(onlyDialog(), "Send answer").hasAttribute("disabled")).toBe(true);
  });

  it("shows a draft of the model without sending it", async () => {
    const { ask, click, answers } = await render(ClientRequests);
    await ask(sampling("a"));

    await click(onlyDialog(), "Draft with model");

    expect(field(onlyDialog(), "Your answer").value).toBe("a draft");
    expect(answers()).toEqual([]);
  });

  it("rejects a sampling request", async () => {
    const { ask, click, answers } = await render(ClientRequests);
    await ask(sampling("a"));

    await click(onlyDialog(), "Reject");

    expect(answers()).toEqual([["a", { action: "reject" }]]);
    expect(openDialogs()).toEqual([]);
  });

  it("starts in the form, and gives the next form its defaults", async () => {
    const { fixture, ask, click, answers } = await render(ClientRequests);
    await ask(elicitation("a"), elicitation("b"));
    expect(document.activeElement).toBe(onlyDialog().querySelector("input"));

    type(onlyDialog().querySelector("input")!, "Hamburg");
    await settleDialogs(fixture);
    await click(onlyDialog(), "Submit");

    expect(answers()).toEqual([["a", { action: "accept", content: { city: "Hamburg" } }]]);
    expect(textOf(onlyDialog())).toContain("message b");
    expect(onlyDialog().querySelector("input")!.value).toBe("Berlin");
  });

  it.each([
    ["Cancel", "cancel"],
    ["Decline", "decline"],
  ])("answers an elicitation with %s", async (label, action) => {
    const { ask, click, answers } = await render(ClientRequests);
    await ask(elicitation("a"));

    await click(onlyDialog(), label);

    expect(answers()).toEqual([["a", { action }]]);
    expect(openDialogs()).toEqual([]);
  });

  it("shows a question that arrived before it listened, once", async () => {
    const { ask } = await render(ClientRequests, [sampling("early")]);

    await ask(sampling("early"));

    expect(textOf(onlyDialog())).toContain("question early");
    expect(textOf(onlyDialog())).not.toContain("more waiting");
  });

  it("drops a question the server took back, without answering it", async () => {
    const { ipc, fixture, ask, answers } = await render(ClientRequests);
    await ask(sampling("a"));

    ipc.emit("mcp://client-request-done", { id: "a" });
    await settleDialogs(fixture);

    expect(openDialogs()).toEqual([]);
    expect(answers()).toEqual([]);
  });
});

describe("questions of a flow and of a server at once", () => {
  const confirm: ConfirmEvent = {
    id: "flow",
    request: { runId: "r", stepId: "s", server: "weather", tool: "forecast", arguments: {} },
  };

  it.each(["flow first", "server first"])(
    "answers the dialog on top and keeps the other, %s",
    async (order) => {
      const { ipc, fixture, ask, click, answers } = await render(Both);
      const askFlow = async () => {
        ipc.emit("flow://confirm", confirm);
        await settleDialogs(fixture);
      };
      if (order === "flow first") {
        await askFlow();
        await ask(sampling("a"));
      } else {
        await ask(sampling("a"));
        await askFlow();
      }
      const [below, top] = openDialogs();
      expect(top!.contains(document.activeElement)).toBe(true);

      await click(top!, order === "flow first" ? "Reject" : "Deny");

      expect(answers()).toEqual([
        order === "flow first" ? ["a", { action: "reject" }] : ["flow", "deny"],
      ]);
      expect(onlyDialog()).toBe(below);
    },
  );
});
