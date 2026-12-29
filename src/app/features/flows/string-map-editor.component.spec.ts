import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { StringMapEditor } from "./string-map-editor";

/** The editor with a parent that keeps the emitted values. */
async function render(initial: Record<string, string>) {
  const fixture = TestBed.createComponent(StringMapEditor);
  const emitted: Record<string, string>[] = [];
  fixture.componentRef.setInput("value", initial);
  fixture.componentRef.setInput("keyLabel", "value");
  fixture.componentInstance.valueChange.subscribe((value) => {
    emitted.push(value);
    fixture.componentRef.setInput("value", value);
  });
  await fixture.whenStable();
  const host = fixture.nativeElement as HTMLElement;
  const named = <T extends HTMLElement = HTMLInputElement>(name: string) =>
    host.querySelector<T>(`[aria-label="${name}"]`)!;
  const press = async (element: HTMLElement) => {
    element.focus();
    element.click();
    await fixture.whenStable();
  };
  const change = async (input: HTMLInputElement, text: string) => {
    input.value = text;
    input.dispatchEvent(new Event("change"));
    await fixture.whenStable();
  };
  const add = () =>
    Array.from(host.querySelectorAll("button")).find(
      (b) => b.textContent!.trim() === "+ Add value",
    )!;
  return { host, emitted, named, press, change, add };
}

describe("StringMapEditor", () => {
  it("names every field with its row", async () => {
    const { host } = await render({ city: "Bern", units: "c" });

    expect(
      Array.from(host.querySelectorAll("[aria-label]"), (e) => e.getAttribute("aria-label")),
    ).toEqual([
      "value name, row 1",
      "Value of city",
      "Remove city",
      "value name, row 2",
      "Value of units",
      "Remove units",
    ]);
  });

  it("adds, renames and sets a value", async () => {
    const { emitted, named, press, change, add } = await render({});

    await press(add());
    await change(named("value name, row 1"), "city");
    await change(named("Value of city"), "Bern");

    expect(emitted.at(-1)).toEqual({ city: "Bern" });
  });

  it("does not rename a row to a name that is already used", async () => {
    const { emitted, named, change } = await render({ a: "1", b: "2" });

    await change(named("value name, row 2"), "a");

    expect(emitted).toEqual([]);
  });

  it("keeps the focus in the editor when rows are removed", async () => {
    const { emitted, named, press, add } = await render({ a: "1", b: "2", c: "3" });

    await press(named("Remove a"));
    expect(document.activeElement).toBe(named("Remove b"));

    await press(named("Remove c"));
    expect(emitted.at(-1)).toEqual({ b: "2" });
    expect(document.activeElement).toBe(add());
  });
});
