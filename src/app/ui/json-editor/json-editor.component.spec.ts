import { Component, signal } from "@angular/core";
import { TestBed } from "@angular/core/testing";
import { undo } from "@codemirror/commands";
import { language } from "@codemirror/language";
import { forceLinting, forEachDiagnostic } from "@codemirror/lint";
import { EditorView } from "@codemirror/view";
import { HxCommandRegistry } from "@gravionlabs/helix-app";
import { describe, expect, it, vi } from "vitest";
import { settle } from "../../../testing/screen";
import { JsonEditor } from "./json-editor";

/** A caller that keeps what the editor reports, as the playground and the mock entries do. */
@Component({
  imports: [JsonEditor],
  template: `<app-json-editor
    aria-label="Arguments"
    [reserved]="reserved()"
    [value]="text()"
    (valueChange)="keep($event)"
  />`,
})
class Caller {
  readonly reserved = signal<string | null>(null);
  readonly text = signal('{"a":1}');
  readonly events: string[] = [];

  keep(text: string): void {
    this.events.push(text);
    this.text.set(text);
  }
}

async function open() {
  const fixture = TestBed.createComponent(Caller);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const content = () => page.querySelector<HTMLElement>(".cm-content") as HTMLElement;
  const view = () => EditorView.findFromDOM(content()) as EditorView;
  const shown = () => view().state.doc.toString();
  const type = async (insert: string, from = 0, to = from) => {
    view().dispatch({ changes: { from, to, insert }, userEvent: "input.type" });
    await settle(fixture);
  };
  const set = async (text: string) => {
    fixture.componentInstance.text.set(text);
    await settle(fixture);
  };
  const undoOnce = async () => {
    undo(view());
    await settle(fixture);
  };
  const { events } = fixture.componentInstance;
  return { fixture, page, content, view, shown, type, set, undoOnce, events };
}

/** The linter waits for a pause after a change; this runs it now. */
async function diagnostics(view: EditorView) {
  forceLinting(view);
  await new Promise((resolve) => setTimeout(resolve));
  const found: { from: number; message: string }[] = [];
  forEachDiagnostic(view.state, ({ message }, from) => found.push({ from, message }));
  return found;
}

describe("the JSON editor", () => {
  it("shows its text as JSON, the only language", async () => {
    const { shown, view } = await open();

    expect(shown()).toBe('{"a":1}');
    expect(view().state.facet(language)?.name).toBe("json");
  });

  it("gives an event for what the user types and keeps the text over its echo", async () => {
    const { type, shown, events, view } = await open();
    const before = view();

    await type(" ", 0);

    expect(events).toEqual([' {"a":1}']);
    expect(shown()).toBe(' {"a":1}');
    expect(view()).toBe(before);
  });

  it("takes a text set from outside without an event", async () => {
    const { set, shown, events } = await open();

    await set('{"b":2}');
    expect(shown()).toBe('{"b":2}');

    await set("");
    expect(shown()).toBe("");
    expect(events).toEqual([]);
  });

  it("does not undo behind a text set from outside", async () => {
    const { type, set, undoOnce, shown, events } = await open();
    await type("x", 0, 2);

    await set("[1]");
    await undoOnce();
    expect(shown()).toBe("[1]");

    await type("2", 2);
    await undoOnce();
    await undoOnce();
    expect(shown()).toBe("[1]");
    expect(events.at(-1)).toBe("[1]");
  });

  it("keeps the focus when the text is set from outside", async () => {
    const { view, set, content } = await open();
    document.body.append(content().closest("app-json-editor")?.parentElement as HTMLElement);
    view().focus();

    await set("[]");

    expect(document.activeElement).toBe(content());
    document.body.replaceChildren();
  });

  it("marks invalid JSON at its place with a message, until it is valid", async () => {
    const { set, view, page } = await open();

    await set('{"a":1,}');
    const [problem] = await diagnostics(view());

    expect(problem?.from).toBe(7);
    expect(problem?.message).toContain("JSON");
    expect(page.querySelector(".cm-gutter-lint")).not.toBeNull();

    await set('{"a":1}');
    expect(await diagnostics(view())).toEqual([]);
  });

  it("puts the caller's name on the text box, not on the element around it", async () => {
    const { content, page } = await open();

    expect(content().getAttribute("aria-label")).toBe("Arguments");
    expect(page.querySelector("app-json-editor")?.hasAttribute("aria-label")).toBe(false);
  });

  it("leaves Tab to move the focus on", async () => {
    const { content, shown } = await open();
    const tab = new KeyboardEvent("keydown", { key: "Tab", bubbles: true, cancelable: true });

    content().dispatchEvent(tab);

    expect(tab.defaultPrevented).toBe(false);
    expect(shown()).toBe('{"a":1}');
  });
});

describe("the JSON editor with Ctrl+Enter", () => {
  async function withCommand(enabled: boolean, reserved: string | null = null) {
    const editor = await open();
    editor.fixture.componentInstance.reserved.set(reserved);
    await settle(editor.fixture);
    // As for a tool call: the command cannot run again while its own run is going on.
    let running = false;
    const run = vi.fn(() => {
      running = true;
    });
    TestBed.inject(HxCommandRegistry).register({
      id: "run",
      title: "Run",
      shortcut: "Mod+Enter",
      enabled: () => enabled && !running,
      run,
    });
    // happy-dom is no Mac, so `Mod` is Ctrl.
    const press = (init: KeyboardEventInit = {}) =>
      editor.content().dispatchEvent(
        new KeyboardEvent("keydown", {
          key: "Enter",
          code: "Enter",
          keyCode: 13,
          ctrlKey: true,
          bubbles: true,
          cancelable: true,
          ...init,
        }),
      );
    return { ...editor, run, press };
  }

  it("runs the command and adds no blank line", async () => {
    const { press, run, shown } = await withCommand(true);

    press();

    expect(run).toHaveBeenCalledOnce();
    expect(shown()).toBe('{"a":1}');
  });

  it("swallows a held key without running again", async () => {
    const { press, run, shown } = await withCommand(true);

    press({ repeat: true });

    expect(run).not.toHaveBeenCalled();
    expect(shown()).toBe('{"a":1}');
  });

  it("adds the blank line while the command is not enabled", async () => {
    const { press, run, shown } = await withCommand(false);

    press();

    expect(run).not.toHaveBeenCalled();
    expect(shown()).toContain("\n");
  });

  it("keeps the reserved key from the editor while its command runs", async () => {
    const { press, run, shown } = await withCommand(true, "run");

    press();
    press({ repeat: true });
    press();

    expect(run).toHaveBeenCalledOnce();
    expect(shown()).toBe('{"a":1}');
  });

  it("keeps the reserved key from the editor while its command is not enabled", async () => {
    const { press, run, shown } = await withCommand(false, "run");

    press();

    expect(run).not.toHaveBeenCalled();
    expect(shown()).toBe('{"a":1}');
  });

  it("runs nothing above a modal dialog", async () => {
    const { press, run } = await withCommand(true);
    const dialog = document.createElement("div");
    dialog.setAttribute("aria-modal", "true");
    document.body.append(dialog);

    press();
    dialog.remove();

    expect(run).not.toHaveBeenCalled();
  });
});
