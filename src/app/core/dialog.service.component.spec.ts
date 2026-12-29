import { Component } from "@angular/core";
import { TestBed, type ComponentFixture } from "@angular/core/testing";
import { HxConfirmDialog } from "@gravionlabs/helix-ui";
import { describe, expect, it } from "vitest";
import { button, field, settle, textOf, type } from "../../testing/screen";
import { DialogService } from "./dialog.service";

@Component({
  imports: [HxConfirmDialog],
  template: `<hx-confirm-dialog />`,
})
class Root {}

let fixture: ComponentFixture<Root>;

async function render(): Promise<DialogService> {
  fixture = TestBed.createComponent(Root);
  await settle(fixture);
  return TestBed.inject(DialogService);
}

/** The dialogs are in an overlay outside the component. */
function open(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>("[role=dialog], [role=alertdialog]"));
}

async function shown(): Promise<HTMLElement> {
  await settle(fixture);
  await settle(fixture);
  const all = open();
  expect(all).toHaveLength(1);
  return all[0]!;
}

async function press(target: Element, key: "Enter" | "Escape"): Promise<void> {
  const keyCode = key === "Enter" ? 13 : 27;
  target.dispatchEvent(new KeyboardEvent("keydown", { key, keyCode, bubbles: true }));
  await settle(fixture);
}

async function click(dialog: HTMLElement, label: string): Promise<void> {
  button(dialog, label).click();
  await settle(fixture);
}

describe("confirm", () => {
  it("answers yes for the accept button, with the focus on the reject button", async () => {
    const dialogs = await render();
    const answer = dialogs.confirm("Delete this?", { confirmLabel: "Delete", danger: true });

    const dialog = await shown();
    expect(textOf(dialog)).toContain("Delete this?");
    expect(document.activeElement).toBe(button(dialog, "Cancel"));
    expect(button(dialog, "Delete").className).toContain("danger");
    await click(dialog, "Delete");

    await expect(answer).resolves.toBe(true);
    expect(open()).toHaveLength(0);
  });

  it("labels the accept button OK, without the danger severity", async () => {
    const dialogs = await render();
    void dialogs.confirm("Go on?");

    expect(button(await shown(), "OK").className).not.toContain("danger");
  });

  it("answers no for the reject button", async () => {
    const dialogs = await render();
    const answer = dialogs.confirm("Delete this?");

    await click(await shown(), "Cancel");

    await expect(answer).resolves.toBe(false);
  });

  it("answers no for Escape", async () => {
    const dialogs = await render();
    const answer = dialogs.confirm("Delete this?");

    await press(await shown(), "Escape");

    await expect(answer).resolves.toBe(false);
    expect(open()).toHaveLength(0);
  });
});

describe("prompt", () => {
  it("holds the initial text, selected, in one field labelled with the question", async () => {
    const dialogs = await render();
    void dialogs.prompt("Rename folder", "old name", "Rename");

    const dialog = await shown();
    const input = field(dialog, "Rename folder");
    expect(dialog.querySelectorAll("input")).toHaveLength(1);
    expect(dialog.getAttribute("aria-label")).toBe("Rename folder");
    expect(input.value).toBe("old name");
    expect(document.activeElement).toBe(input);
    expect([input.selectionStart, input.selectionEnd]).toEqual([0, "old name".length]);
  });

  it("gives the trimmed text for Enter", async () => {
    const dialogs = await render();
    const answer = dialogs.prompt("Name", "old");

    const input = field(await shown(), "Name");
    type(input, "  New name ");
    await press(input, "Enter");

    await expect(answer).resolves.toBe("New name");
    expect(open()).toHaveLength(0);
  });

  it("gives the text for the accept button", async () => {
    const dialogs = await render();
    const answer = dialogs.prompt("Name", "kept", "Create");

    await click(await shown(), "Create");

    await expect(answer).resolves.toBe("kept");
  });

  it.each(["Escape", "Close", "Cancel"] as const)("gives null for %s", async (way) => {
    const dialogs = await render();
    const answer = dialogs.prompt("Name", "typed", "Create", true);

    const dialog = await shown();
    if (way === "Escape") await press(field(dialog, "Name"), "Escape");
    else if (way === "Cancel") await click(dialog, "Cancel");
    else {
      dialog.querySelector<HTMLButtonElement>('button[aria-label="Close"]')!.click();
      await settle(fixture);
    }

    await expect(answer).resolves.toBeNull();
    expect(open()).toHaveLength(0);
  });

  it("gives null for an empty text", async () => {
    const dialogs = await render();
    const answer = dialogs.prompt("Name", "   ");

    await click(await shown(), "OK");

    await expect(answer).resolves.toBeNull();
  });

  it("gives the empty text with allowEmpty", async () => {
    const dialogs = await render();
    const answer = dialogs.prompt("Name", "   ", "Create", true);

    await click(await shown(), "Create");

    await expect(answer).resolves.toBe("");
  });
});

describe("several questions at once", () => {
  it("shows them one after the other, and each caller gets its own answer", async () => {
    const dialogs = await render();
    const first = dialogs.prompt("First name");
    const second = dialogs.confirm("Second?");
    const third = dialogs.prompt("Third name");

    let dialog = await shown();
    type(field(dialog, "First name"), "one");
    await click(dialog, "OK");
    dialog = await shown();
    expect(textOf(dialog)).toContain("Second?");
    await click(dialog, "OK");
    dialog = await shown();
    type(field(dialog, "Third name"), "three");
    await click(dialog, "OK");

    await expect(Promise.all([first, second, third])).resolves.toEqual(["one", true, "three"]);
    expect(open()).toHaveLength(0);
  });
});
