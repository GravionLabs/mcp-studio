import { signal } from "@angular/core";
import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, field, settle, textOf, type } from "../../../testing/screen";
import type { TestSuite, TestSuiteInput } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { FileDialogService } from "../../core/file-dialog.service";
import { ExplorerStore } from "../explorer/explorer.store";
import { ServersStore } from "../servers/servers.store";
import { SuitesPage } from "./suites-page";

const suite: TestSuite = {
  id: "s1",
  serverId: "srv",
  name: "Issues",
  systemPrompt: "Be brief.",
  createdAt: 1,
  updatedAt: 1,
  cases: [
    {
      id: "c1",
      input: "Which are open?",
      expectation: { kind: "tool", name: "list_issues" },
      notes: "first",
    },
    { id: "c2", input: "Hello", expectation: { kind: "noTool" }, notes: null },
    { id: "c3", input: "Who?", expectation: { kind: "answer", contains: "me" }, notes: null },
  ],
};

/** What saving `suite` without a change sends. */
const unchanged: TestSuiteInput = {
  serverId: "srv",
  name: "Issues",
  systemPrompt: "Be brief.",
  cases: suite.cases,
};

async function open() {
  const ipc = fakeIpc({ testSuiteList: [suite], testSuiteSave: suite });
  TestBed.configureTestingModule({
    providers: [
      ...ipc.providers,
      { provide: DialogService, useValue: {} },
      { provide: FileDialogService, useValue: {} },
      { provide: ServersStore, useValue: { servers: signal([{ id: "srv", name: "GitHub" }]) } },
      {
        provide: ExplorerStore,
        useValue: {
          snapshot: () => ({ tools: [{ name: "list_issues" }, { name: "create_issue" }] }),
        },
      },
    ],
  });
  const fixture = TestBed.createComponent(SuitesPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const press = async (element: HTMLElement) => {
    element.click();
    await settle(fixture);
  };
  const load = () => press(page.querySelector<HTMLElement>("[hx-list-row]") as HTMLElement);
  const enter = async (label: string, value: string) => {
    type(field(page, label), value);
    await settle(fixture);
  };
  const saved = () => ipc.calls.filter((call) => call.command === "testSuiteSave");
  // The suggestions are in an overlay outside the component.
  const options = () => Array.from(document.querySelectorAll<HTMLElement>("[role=option]"));
  return { fixture, page, press, load, enter, saved, options };
}

describe("the Test suites page", () => {
  it("loads a suite into the form", async () => {
    const { page, load } = await open();

    await load();

    expect(field(page, "Name").value).toBe("Issues");
    expect(field(page, "System prompt").value).toBe("Be brief.");
    expect(field(page, "Input of case 1").value).toBe("Which are open?");
    expect(page.querySelector<HTMLInputElement>('input[aria-label="Tool of case 1"]')?.value).toBe(
      "list_issues",
    );
    expect(field(page, "Text of case 3").value).toBe("me");
  });

  it("saves a suite without a change as it was", async () => {
    const { page, press, load, saved } = await open();
    await load();

    await press(button(page, "Save"));

    expect(saved().map((call) => call.args)).toEqual([["s1", unchanged]]);
  });

  it("changes a check and saves it", async () => {
    const { fixture, page, press, load, enter, saved } = await open();
    await load();

    await choose(fixture, page, "Expectation of case 2", "answers with");
    await enter("Text of case 2", "hi");
    await press(button(page, "Save"));

    const input = saved()[0]?.args[1] as TestSuiteInput;
    expect(input.cases[1]?.expectation).toEqual({ kind: "answer", contains: "hi" });
  });

  it("offers the tools that match the typed text and takes one", async () => {
    const { page, press, load, enter, saved, options } = await open();
    await load();

    await enter("Tool of case 1", "CREATE");
    expect(options().map(textOf)).toEqual(["create_issue"]);
    await press(options()[0] as HTMLElement);
    await press(button(page, "Save"));

    const input = saved()[0]?.args[1] as TestSuiteInput;
    expect(input.cases[0]?.expectation).toEqual({ kind: "tool", name: "create_issue" });
  });

  it("takes a tool name the server does not list, and needs one", async () => {
    const { page, press, load, enter, saved } = await open();
    await load();

    await enter("Tool of case 1", "");
    expect(textOf(page)).toContain("Case 1 names no tool.");
    expect((button(page, "Save") as HTMLButtonElement).disabled).toBe(true);

    await enter("Tool of case 1", "not_yet_there");
    await press(button(page, "Save"));

    const input = saved()[0]?.args[1] as TestSuiteInput;
    expect(input.cases[0]?.expectation).toEqual({ kind: "tool", name: "not_yet_there" });
  });
});
