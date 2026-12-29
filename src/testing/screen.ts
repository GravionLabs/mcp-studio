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

/** The error text of the field that holds this control or group label. */
export function errorOf(root: Element, label: string): string {
  const found = Array.from(root.querySelectorAll("hx-field")).find((element) => {
    const own = element.querySelector(":scope > .hx-field-label");
    return own && textOf(own).replace(/ \*$/, "") === label;
  });
  if (!found) throw new Error(`no hx-field "${label}"`);
  const error = found.querySelector(":scope > .hx-field-error");
  if (!error) throw new Error(`hx-field "${label}" has no place for an error`);
  return textOf(error);
}

/**
 * The first control matching `selector` that a label starting with this text names: by nesting it or by `for`,
 * as `hx-field` does. Without such a label, the first control whose `aria-label` starts with the text.
 */
function control<T extends HTMLElement>(root: Element, label: string, selector: string): T | null {
  for (const element of Array.from(root.querySelectorAll("label"))) {
    if (!textOf(element).startsWith(label)) continue;
    const named = element.htmlFor
      ? root.querySelector<T>(`:is(${selector})[id="${element.htmlFor}"]`)
      : element.querySelector<T>(selector);
    if (named) return named;
  }
  const all = Array.from(root.querySelectorAll<T>(selector));
  return all.find((element) => element.getAttribute("aria-label")?.startsWith(label)) ?? null;
}

/** The input or text area with this label. */
export function field(root: Element, label: string): HTMLInputElement {
  const found = control<HTMLInputElement>(root, label, "input, textarea");
  if (!found) throw new Error(`no field "${label}"`);
  return found;
}

/** Opens the `hx-select` with this label and clicks the option with exactly this text. */
export async function choose(
  fixture: ComponentFixture<unknown>,
  root: Element,
  label: string,
  option: string,
): Promise<void> {
  const trigger = control<HTMLButtonElement>(root, label, ".hx-select-trigger");
  if (!trigger) throw new Error(`no select "${label}"`);
  if (trigger.disabled) throw new Error(`select "${label}" is disabled`);
  trigger.click();
  await settle(fixture);
  // The list is in an overlay outside the component; the trigger names it.
  const list = trigger.ownerDocument.getElementById(trigger.getAttribute("aria-controls") ?? "");
  const all = Array.from(list?.querySelectorAll<HTMLElement>("[role=option]") ?? []);
  const found = all.find((element) => textOf(element) === option);
  if (!found) throw new Error(`no option "${option}" among: ${all.map(textOf).join(" | ")}`);
  if (found.getAttribute("aria-disabled") === "true") {
    throw new Error(`option "${option}" is disabled`);
  }
  found.click();
  await settle(fixture);
}

export function type(input: HTMLInputElement, value: string): void {
  input.value = value;
  input.dispatchEvent(new Event("input"));
}
