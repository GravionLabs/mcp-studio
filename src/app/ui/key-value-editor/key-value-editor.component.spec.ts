import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { KeyValueEditor } from "./key-value-editor";
import type { KeyValueRow } from "./key-value-row";

const ROWS: KeyValueRow[] = [
  { key: "API_KEY", value: "s3cr3t", secret: true },
  { key: "UNITS", value: "celsius" },
];

/** The editor with a parent that keeps the emitted rows. */
async function render(initial: KeyValueRow[]) {
  const fixture = TestBed.createComponent(KeyValueEditor);
  const emitted: KeyValueRow[][] = [];
  fixture.componentRef.setInput("rows", initial);
  fixture.componentInstance.rowsChange.subscribe((rows) => {
    emitted.push(rows);
    fixture.componentRef.setInput("rows", rows);
  });
  await fixture.whenStable();
  const host = fixture.nativeElement as HTMLElement;
  const named = <T extends HTMLElement = HTMLInputElement>(name: string) =>
    host.querySelector<T>(`[aria-label="${name}"]`)!;
  const names = () =>
    Array.from(host.querySelectorAll("[aria-label]"), (e) => e.getAttribute("aria-label"));
  const press = async (element: HTMLElement) => {
    element.focus();
    element.click();
    await fixture.whenStable();
  };
  const add = () =>
    Array.from(host.querySelectorAll("button")).find((b) => b.textContent!.trim() === "+ Add")!;
  return { fixture, host, emitted, named, names, press, add };
}

function type(input: HTMLInputElement, value: string) {
  input.value = value;
  input.dispatchEvent(new Event("input"));
}

describe("KeyValueEditor", () => {
  it("names every field with its row, also when a name is empty or used twice", async () => {
    const { names } = await render([
      { key: "A", value: "1" },
      { key: "A", value: "2" },
      { key: " ", value: "" },
    ]);

    expect(names()).toEqual([
      "Name, row 1",
      "Value, row 1 (A)",
      "Secret, row 1 (A)",
      "Remove row 1 (A)",
      "Name, row 2",
      "Value, row 2 (A)",
      "Secret, row 2 (A)",
      "Remove row 2 (A)",
      "Name, row 3",
      "Value, row 3",
      "Secret, row 3",
      "Remove row 3",
    ]);
  });

  it("masks a secret value and keeps it out of the markup", async () => {
    const { host, named } = await render(ROWS);

    expect(named("Value, row 1 (API_KEY)").type).toBe("password");
    expect(named("Value, row 1 (API_KEY)").value).toBe("s3cr3t");
    expect(named("Value, row 2 (UNITS)").type).toBe("text");
    expect(host.outerHTML).not.toContain("s3cr3t");
  });

  it("adds, renames and marks a row as secret", async () => {
    const { emitted, named, press, add } = await render([]);

    await press(add());
    type(named("Name, row 1"), "TOKEN");
    await press(named("Secret, row 1"));

    expect(emitted.at(-1)).toEqual([{ key: "TOKEN", value: "", secret: true }]);
  });

  it("keeps the focus on the button of a row that moves up after a removal", async () => {
    const { emitted, named, press } = await render(ROWS);

    await press(named("Remove row 1 (API_KEY)"));

    expect(emitted.at(-1)).toEqual([ROWS[1]]);
    expect(document.activeElement).toBe(named("Remove row 1 (UNITS)"));
  });

  it("moves the focus to Add when the last row is removed, and keeps it there on add", async () => {
    const { named, press, add } = await render(ROWS);

    await press(named("Remove row 2 (UNITS)"));
    expect(document.activeElement).toBe(add());

    await press(add());
    expect(document.activeElement).toBe(add());
  });
});
