// @vitest-environment happy-dom
import { describe, expect, it } from "vitest";
import { hasModalDialog } from "./shortcuts";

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
