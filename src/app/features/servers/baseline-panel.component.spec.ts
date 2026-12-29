import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf, type } from "../../../testing/screen";
import type { BaselineComparison } from "../../core/bindings";
import { FileDialogService } from "../../core/file-dialog.service";
import { IpcError } from "../../core/ipc-error";
import { KEY_VALUE_STORE } from "../../core/storage";
import { BaselinePanel } from "./baseline-panel";

const side: BaselineComparison["before"] = {
  format: "mcp-studio-baseline",
  version: 1,
  server: { name: "Weather", version: "1.0.0" },
  protocolVersion: "2025-11-25",
  tools: [],
  resources: [],
  resourceTemplates: [],
  prompts: [],
};

const compared = (changes: BaselineComparison["comparison"]["changes"]): BaselineComparison => ({
  before: side,
  after: { ...side, server: { name: "Weather", version: "2.0.0" } },
  comparison: { changes, tools: [], tokensBefore: 0, tokensAfter: 0, tokenSource: "estimate" },
  callsNotRun: [],
});

async function render(answer: () => BaselineComparison, more: Parameters<typeof fakeIpc>[0] = {}) {
  const ipc = fakeIpc({
    baselineCalls: { revision: "r1", calls: [] },
    baselineCompare: answer,
    ...more,
  });
  TestBed.configureTestingModule({
    providers: [
      ...ipc.providers,
      {
        provide: FileDialogService,
        useValue: {
          pickOpenPath: async () => "/tmp/b.json",
          pickSavePath: async () => "/tmp/b.json",
        },
      },
      { provide: KEY_VALUE_STORE, useValue: { get: () => null, set: () => undefined } },
    ],
  });
  const fixture = TestBed.createComponent(BaselinePanel);
  fixture.componentRef.setInput("serverId", "s1");
  fixture.componentRef.setInput("serverName", "Weather");
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const compare = async () => {
    button(page, "Compare with baseline…").click();
    await settle(fixture);
  };
  return { fixture, page, compare, ipc };
}

describe("BaselinePanel", () => {
  it("shows the changes, and drops them for another server", async () => {
    const { fixture, page, compare } = await render(() =>
      compared([
        {
          kind: "changed",
          subject: "server",
          name: "Weather",
          path: "version",
          impact: "compatible",
          message: "version changed",
          values: null,
        },
      ]),
    );
    expect(button(page, "Save baseline…")).toBeTruthy();
    await compare();
    expect(textOf(page)).toContain("Compatible changes");
    expect(textOf(page)).toContain("Server Weather — version changed");
    expect(textOf(page.querySelector(".diff tbody")!)).toBe("/version1.0.02.0.0");
    // Each table is a Helix table in a region that scrolls and takes the keyboard.
    const tables = Array.from(page.querySelectorAll("table"));
    expect(tables.map((table) => table.classList.contains("hx-table"))).toEqual([true, true]);
    expect(
      tables.map((table) => table.closest<HTMLElement>(".hx-table-scroll[role=region]")?.tabIndex),
    ).toEqual([0, 0]);

    fixture.componentRef.setInput("serverId", "s2");
    await settle(fixture);
    expect(textOf(page)).not.toContain("Compatible changes");
  });

  it("says when nothing changed, and shows why a file is refused instead", async () => {
    let refused = false;
    const { fixture, page, compare } = await render(() => {
      if (refused) throw new IpcError("baseline_compare", "unsupported baseline version 2");
      return compared([]);
    });
    button(page, "Compare with baseline…").click();
    fixture.detectChanges();
    // No second run can start while one is under way.
    expect(button(page, "Compare with baseline…").hasAttribute("disabled")).toBe(true);
    expect(button(page, "Save baseline…").hasAttribute("disabled")).toBe(true);
    await settle(fixture);
    expect(button(page, "Save baseline…").hasAttribute("disabled")).toBe(false);
    expect(textOf(page)).toContain("No changes: the server matches the baseline.");

    refused = true;
    await compare();
    expect(textOf(page.querySelector("[role=alert]")!)).toBe("unsupported baseline version 2");
    expect(textOf(page)).not.toContain("No changes");
  });

  it("runs the calls of a baseline only after the list is confirmed", async () => {
    const call = (index: number, name: string, readOnly: boolean) => ({
      index,
      name,
      tool: "t",
      arguments: {},
      readOnly,
    });
    const { fixture, page, compare, ipc } = await render(() => compared([]), {
      baselineCalls: { revision: "r1", calls: [call(0, "reads", true), call(1, "writes", false)] },
    });
    await compare();
    const boxes = () =>
      Array.from(page.querySelectorAll<HTMLInputElement>(".calls input[type=checkbox]"));
    expect(boxes().map((box) => box.checked)).toEqual([true, false]);
    expect(textOf(page.querySelectorAll(".calls li")[1]!)).toContain("not read-only");
    expect(textOf(page.querySelectorAll(".calls li")[0]!)).not.toContain("not read-only");
    expect(ipc.calls.map((c) => c.command)).not.toContain("baselineCompare");

    boxes()[1]!.click();
    await settle(fixture);
    button(page, "Run and compare").click();
    await settle(fixture);
    expect(ipc.calls.at(-1)?.args[2]).toEqual({ revision: "r1", indices: [0, 1] });
    expect(page.querySelector(".calls")).toBeNull();
    expect(textOf(page)).toContain("No changes");
  });

  it("saves the chosen calls with their options", async () => {
    const offer = (requestId: string, readOnly: boolean) => ({
      requestId,
      name: requestId,
      tool: "t",
      arguments: {},
      readOnly,
    });
    const { fixture, page, ipc } = await render(() => compared([]), {
      baselineCallOffers: [offer("reads", true), offer("writes", false)],
      baselineSave: { calls: 1, failed: 0 },
    });
    button(page, "Save baseline…").click();
    await settle(fixture);
    page.querySelector<HTMLInputElement>(".options input[type=checkbox]")!.click();
    await settle(fixture);
    const [own, all] = Array.from(page.querySelectorAll("textarea"));
    type(own as unknown as HTMLInputElement, "/a");
    type(all as unknown as HTMLInputElement, "/b");
    await settle(fixture);
    button(page, "Run and save…").click();
    await settle(fixture);
    expect(ipc.calls.at(-1)).toEqual({
      command: "baselineSave",
      args: [
        "s1",
        "/tmp/b.json",
        [{ requestId: "reads", exact: true, ignore: ["/a"] }],
        ["/b"],
        null,
      ],
    });
    expect(page.querySelector(".calls")).toBeNull();
  });
});
