import { signal } from "@angular/core";
import { TestBed } from "@angular/core/testing";
import { provideRouter, Router } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, field, settle, textOf, type } from "../../../testing/screen";
import type { TestSuite, TestSuiteInput } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { FileDialogService } from "../../core/file-dialog.service";
import { ToastService } from "../../core/toast.service";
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

describe("a link to a suite", () => {
  const other: TestSuite = { ...suite, id: "s2", serverId: "two", name: "Pages", cases: [] };
  const first: TestSuite = { ...suite, id: "s0", serverId: "one", name: "First", cases: [] };
  const lists: Record<string, TestSuite[]> = { one: [first], two: [other] };

  async function link(
    server: string,
    id: string,
    testSuiteList: (serverId: unknown) => TestSuite[] | Promise<TestSuite[]> = (serverId) =>
      lists[String(serverId)] ?? [],
  ) {
    const ipc = fakeIpc({ testSuiteList });
    const servers = [
      { id: "one", name: "One" },
      { id: "two", name: "Two" },
    ];
    TestBed.configureTestingModule({
      providers: [
        provideRouter([]),
        ...ipc.providers,
        { provide: DialogService, useValue: {} },
        { provide: FileDialogService, useValue: {} },
        { provide: ServersStore, useValue: { servers: signal(servers) } },
        { provide: ExplorerStore, useValue: { snapshot: () => ({ tools: [] }) } },
      ],
    });
    const navigate = vi.spyOn(TestBed.inject(Router), "navigate").mockResolvedValue(true);
    const fixture = TestBed.createComponent(SuitesPage);
    const page = fixture.nativeElement as HTMLElement;
    const follow = async (nextServer?: string, nextSuite?: string) => {
      fixture.componentRef.setInput("server", nextServer);
      fixture.componentRef.setInput("suite", nextSuite);
      await settle(fixture);
    };
    await follow(server, id);
    const rows = () => Array.from(page.querySelectorAll(".hx-list-row-label"), textOf);
    const name = () => (page.querySelector(".editor h2") ? field(page, "Name").value : null);
    const toasts = () =>
      TestBed.inject(ToastService)
        .toasts()
        .map((t) => t.message);
    const asked = () => ipc.calls.map((c) => c.args[0]);
    return { fixture, navigate, follow, rows, name, toasts, asked };
  }

  it("chooses its server, not the first one, and follows the same link again", async () => {
    const { navigate, follow, rows, name, asked } = await link("two", "s2");

    expect(rows()).toEqual(["Pages"]);
    expect(name()).toBe("Pages");
    expect(asked()).toEqual(["two"]);
    expect(navigate).toHaveBeenCalledWith([], {
      queryParams: { server: null, suite: null },
      queryParamsHandling: "merge",
      replaceUrl: true,
    });

    await follow();
    await follow("one", "s0");
    expect(name()).toBe("First");
    await follow();
    await follow("two", "s2");
    expect(name()).toBe("Pages");
  });

  it("says that a suite does not exist", async () => {
    const { rows, name, toasts } = await link("two", "gone");

    expect(rows()).toEqual(["Pages"]);
    expect(name()).toBeNull();
    expect(toasts()).toEqual(["This test suite does not exist"]);
  });

  it("shows the first server after a link to a server that does not exist", async () => {
    const { follow, rows, toasts } = await link("gone", "s9");

    expect(toasts()).toEqual(["This test suite does not exist"]);
    await follow();
    expect(rows()).toEqual(["First"]);
  });

  it("ignores the answer for a server that is no longer chosen", async () => {
    let answerTwo: (suites: TestSuite[]) => void = () => undefined;
    const { fixture, follow, rows, name, toasts } = await link("two", "s2", (serverId) =>
      serverId === "two" ? new Promise((resolve) => (answerTwo = resolve)) : [first],
    );

    await follow("one", "s0");
    answerTwo([other]);
    await settle(fixture);

    expect(rows()).toEqual(["First"]);
    expect(name()).toBe("First");
    expect(toasts()).toEqual([]);
  });
});
