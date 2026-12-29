// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { allowsShortcut, hasModalDialog } from "./shortcuts";

function page(html: string): HTMLElement {
  const root = document.createElement("div");
  root.innerHTML = html;
  return root;
}

describe("hasModalDialog", () => {
  it("finds a modal dialog", () => {
    expect(hasModalDialog(page('<div><div role="dialog" aria-modal="true"></div></div>'))).toBe(
      true,
    );
  });

  it("ignores a dialog that is not modal, and a page without one", () => {
    expect(hasModalDialog(page('<div role="dialog" aria-modal="false"></div>'))).toBe(false);
    expect(hasModalDialog(page('<div role="dialog"></div>'))).toBe(false);
    expect(hasModalDialog(page(""))).toBe(false);
  });
});

describe("allowsShortcut", () => {
  /** The key as it arrives from the element with the id `from`. */
  function allowed(html: string, init: KeyboardEventInit = {}): boolean {
    const root = page(html);
    let result: boolean | undefined;
    root.addEventListener("keydown", (event) => (result = allowsShortcut(event, root)));
    root
      .querySelector("#from")!
      .dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true, ...init }));
    return result!;
  }

  it("keeps a letter for a select, a list box and a menu", () => {
    expect(allowed('<button id="from" role="combobox"></button>')).toBe(false);
    expect(allowed('<ul role="listbox"><li id="from"></li></ul>')).toBe(false);
    expect(allowed('<div role="menu"><button id="from"></button></div>')).toBe(false);
    expect(allowed('<button id="from"></button>')).toBe(true);
  });

  it("lets a key with Ctrl, Alt or Cmd through there", () => {
    const select = '<button id="from" role="combobox"></button>';
    for (const modifier of ["ctrlKey", "altKey", "metaKey"]) {
      expect(allowed(select, { [modifier]: true }), modifier).toBe(true);
    }
    expect(allowed(select, { shiftKey: true })).toBe(false);
  });

  it("allows nothing while a modal dialog is open", () => {
    const dialog = '<div aria-modal="true"></div><button id="from"></button>';
    expect(allowed(dialog)).toBe(false);
    expect(allowed(dialog, { ctrlKey: true })).toBe(false);
  });
});
