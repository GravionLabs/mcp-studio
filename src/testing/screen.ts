// What a component spec does with a rendered page: wait, read and use the controls a user sees.

import type { ComponentFixture } from "@angular/core/testing";

/** Waits until the canned answers have arrived and the page shows them. */
export async function settle(fixture: ComponentFixture<unknown>): Promise<void> {
  // A new task runs after every pending promise, also the chains of the stores.
  await new Promise((resolve) => setTimeout(resolve));
  await fixture.whenStable();
}

/** The text of an element with runs of white space joined. */
export function textOf(element: Element): string {
  return (element.textContent ?? "").replace(/\s+/g, " ").trim();
}

/** The button or link with exactly this text. */
export function button(root: Element, label: string): HTMLElement {
  const all = Array.from(root.querySelectorAll<HTMLElement>("button, a"));
  const found = all.find((element) => textOf(element) === label);
  if (!found) throw new Error(`no button "${label}" among: ${all.map(textOf).join(" | ")}`);
  return found;
}

/** The input or text area of the label that starts with this text. */
export function field(root: Element, label: string): HTMLInputElement {
  const found = Array.from(root.querySelectorAll("label"))
    .find((element) => textOf(element).startsWith(label))
    ?.querySelector<HTMLInputElement>("input, textarea");
  if (!found) throw new Error(`no field "${label}"`);
  return found;
}

export function type(input: HTMLInputElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new Event("input"));
}
