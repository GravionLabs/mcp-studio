import { TestBed } from "@angular/core/testing";
import { EditorView } from "@codemirror/view";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import type { MockEntry } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { ToastService } from "../../core/toast.service";
import { MockEntries } from "./mock-entries";

const add: MockEntry = { position: 0, method: "tools/call", name: "add", durationMs: 12 };
const tools: MockEntry = { position: 2, method: "tools/list", name: null, durationMs: 3 };
const stored = { params: '{"name":"add"}', response: '{"result":3}' };

async function open(canned: CannedAnswers = {}, confirm = true) {
  const ipc = fakeIpc({
    mockEntries: [add, tools],
    mockEntryRead: stored,
    mockList: [],
    ...canned,
  });
  const asked: string[] = [];
  const dialogs = {
    confirm: (message: string) => {
      asked.push(message);
      return Promise.resolve(confirm);
    },
  };
  TestBed.configureTestingModule({
    providers: [...ipc.providers, { provide: DialogService, useValue: dialogs }],
  });
  const fixture = TestBed.createComponent(MockEntries);
  fixture.componentRef.setInput("mockId", "m1");
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const rows = () => Array.from(page.querySelectorAll(".entry"));
  /** Method, name and duration of each entry. */
  const listed = () =>
    rows().map((row) => Array.from(row.querySelectorAll(".head > :not(button)")).map(textOf));
  const press = async (label: string, row = 0) => {
    button(rows()[row] as Element, label).click();
    await settle(fixture);
  };
  const editor = (label: string) => {
    const content = page.querySelector<HTMLElement>(`[aria-label="${label}"] .cm-content`);
    const view = content && EditorView.findFromDOM(content);
    if (!view) throw new Error(`no editor "${label}"`);
    return view;
  };
  const write = async (label: string, text: string) => {
    const view = editor(label);
    view.dispatch({ changes: { from: 0, to: view.state.doc.length, insert: text } });
    await settle(fixture);
  };
  const show = async (mockId: string) => {
    fixture.componentRef.setInput("mockId", mockId);
    await settle(fixture);
  };
  const called = (command: string) =>
    ipc.calls.filter((call) => call.command === command).map((call) => call.args);
  const isOpen = () => page.querySelector("app-mock-entry-editor") !== null;
  return { page, listed, press, editor, write, show, called, isOpen, asked };
}

describe("the entries of a mock", () => {
  it("are listed with method, name and duration, without reading a payload", async () => {
    const { listed, called } = await open();

    expect(listed()).toEqual([
      ["tools/call", "add", "12 ms"],
      ["tools/list", "", "3 ms"],
    ]);
    expect(called("mockEntryRead")).toEqual([]);
  });

  it("show the payloads of the entry that is opened", async () => {
    const { press, editor, called, isOpen } = await open();

    await press("Edit", 1);
    expect(called("mockEntryRead")).toEqual([["m1", 2]]);
    expect(editor("Parameters").state.doc.toString()).toBe(stored.params);
    expect(editor("Response").state.doc.toString()).toBe(stored.response);

    await press("Edit", 1);
    expect(isOpen()).toBe(false);
  });

  it("are opened and closed by a button that keyboard users reach and that says its state", async () => {
    const { page, press, isOpen } = await open();
    const edit = () =>
      page.querySelector('[aria-label="Edit tools/call add"]') as HTMLButtonElement;
    expect([edit().tagName, edit().tabIndex]).toEqual(["BUTTON", 0]);
    expect(edit().getAttribute("aria-expanded")).toBe("false");

    await press("Edit");
    expect(edit().getAttribute("aria-expanded")).toBe("true");
    await press("Cancel");

    expect(isOpen()).toBe(false);
    expect(edit().getAttribute("aria-expanded")).toBe("false");
  });

  it("are saved with both texts and listed again", async () => {
    let entries = [add];
    const { listed, press, write, called, isOpen } = await open({
      mockEntries: () => entries,
      mockEntrySave: () => {
        entries = [{ ...add, name: "sum" }];
      },
    });

    await press("Edit");
    await write("Parameters", '{"name":"sum"}');
    await write("Response", '{"error":{"code":1}}');
    await press("Save");

    expect(called("mockEntrySave")).toEqual([
      ["m1", 0, { params: '{"name":"sum"}', response: '{"error":{"code":1}}' }],
    ]);
    expect(isOpen()).toBe(false);
    expect(listed()).toEqual([["tools/call", "sum", "12 ms"]]);
  });

  it("stay open with the reason and the text when they are refused", async () => {
    const { page, press, write, editor } = await open({
      mockEntrySave: () => {
        throw new Error('the response needs either "result" or "error"');
      },
    });

    await press("Edit");
    await write("Response", "{}");
    await press("Save");

    expect(textOf(page.querySelector(".problem") as Element)).toContain("needs either");
    expect(editor("Response").state.doc.toString()).toBe("{}");
  });

  it("keep unsaved changes when the user does not discard them", async () => {
    const { press, write, editor, called, asked } = await open({}, false);

    await press("Edit");
    await write("Parameters", "{}");
    await press("Edit", 1);

    expect(asked).toEqual(["Discard the changes to the open entry?"]);
    expect(called("mockEntryRead")).toEqual([["m1", 0]]);
    expect(editor("Parameters").state.doc.toString()).toBe("{}");
  });

  it("are deleted after the confirmation and listed again", async () => {
    let entries = [add, tools];
    const { page, listed, press, called, isOpen } = await open({
      mockEntries: () => entries,
      mockEntryRemove: (_id, position) => {
        entries = entries.filter((entry) => entry.position !== position);
      },
    });

    await press("Edit");
    await press("Delete");
    expect(called("mockEntryRemove")).toEqual([["m1", 0]]);
    expect(isOpen()).toBe(false);
    expect(listed()).toEqual([["tools/list", "", "3 ms"]]);

    await press("Delete");
    expect(textOf(page)).toContain("The mock has no entry");
  });

  it("are not deleted without the confirmation", async () => {
    const { listed, press, called, asked } = await open({}, false);

    await press("Delete");

    expect(asked[0]).toContain("Delete the recorded tools/call add?");
    expect(called("mockEntryRemove")).toEqual([]);
    expect(listed()).toHaveLength(2);
  });

  it("say why one cannot be read or deleted, or the list not loaded", async () => {
    const fail = (): never => {
      throw new Error("not found: entry 0");
    };
    const { press, isOpen } = await open({ mockEntryRead: fail, mockEntryRemove: fail });
    await press("Edit");
    await press("Delete");
    expect(isOpen()).toBe(false);
    const toasts = TestBed.inject(ToastService).toasts();
    expect(toasts.map((toast) => toast.message)).toEqual([
      "Could not read the entry",
      "Could not delete the entry",
    ]);

    TestBed.resetTestingModule();
    const { page } = await open({ mockEntries: fail });
    expect(textOf(page.querySelector(".problem") as Element)).toContain("not found");
  });

  it("follow the page to another mock", async () => {
    const { listed, press, show, isOpen } = await open({
      mockEntries: (id) => (id === "m1" ? [add] : [tools]),
    });

    await press("Edit");
    await show("m2");

    expect(isOpen()).toBe(false);
    expect(listed()).toEqual([["tools/list", "", "3 ms"]]);
  });
});
