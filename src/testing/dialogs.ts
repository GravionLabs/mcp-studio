// What a component spec does with open dialogs. They are in an overlay outside the component, the one
// on top last.

import type { ComponentFixture } from "@angular/core/testing";
import { vi } from "vitest";
import { settle } from "./screen";

/**
 * happy-dom has no layout, so a dialog would find nothing visible to focus. Restore the mocks after each test.
 */
export function layOutForFocus(): void {
  const rects = [{}] as unknown as DOMRectList;
  vi.spyOn(HTMLElement.prototype, "getClientRects").mockReturnValue(rects);
  const style = document.createElement("style");
  style.textContent = "button, input, textarea { visibility: visible }";
  document.head.append(style);
}

export function openDialogs(): HTMLElement[] {
  return Array.from(document.querySelectorAll<HTMLElement>("[role=dialog]"));
}

/** Waits until a change has reached the dialogs, also one that opens a new dialog. */
export async function settleDialogs(fixture: ComponentFixture<unknown>): Promise<void> {
  await settle(fixture);
  await settle(fixture);
}

export function onlyDialog(): HTMLElement {
  const all = openDialogs();
  const [dialog] = all;
  if (!dialog || all.length !== 1) throw new Error(`expected one dialog, found ${all.length}`);
  return dialog;
}

/** Escape with the focus where it is, then a click beside the dialog on top. */
export async function tryToDismiss(fixture: ComponentFixture<unknown>): Promise<void> {
  const escape = { key: "Escape", keyCode: 27, bubbles: true };
  const focused = document.activeElement;
  const backdrop = () =>
    Array.from(document.querySelectorAll<HTMLElement>(".cdk-overlay-backdrop")).at(-1);
  if (!focused || !backdrop()) throw new Error("no open dialog to dismiss");
  focused.dispatchEvent(new KeyboardEvent("keydown", escape));
  await settleDialogs(fixture);
  backdrop()?.click();
  await settleDialogs(fixture);
}
