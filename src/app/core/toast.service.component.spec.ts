import { Component } from "@angular/core";
import { TestBed, type ComponentFixture } from "@angular/core/testing";
import { HxToast } from "@gravionlabs/helix-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ToastService } from "./toast.service";

@Component({
  imports: [HxToast],
  template: `<hx-toast />`,
})
class Root {}

let fixture: ComponentFixture<Root>;

function render(): ToastService {
  fixture = TestBed.createComponent(Root);
  fixture.detectChanges();
  return TestBed.inject(ToastService);
}

function shown(): HTMLElement[] {
  fixture.detectChanges();
  return Array.from((fixture.nativeElement as HTMLElement).querySelectorAll(".hx-toast-item"));
}

function text(item: HTMLElement, part: "summary" | "detail"): string | undefined {
  return item.querySelector(`.hx-toast-${part}`)?.textContent?.trim();
}

describe("ToastService with hx-toast", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it.each([
    ["info", 4000],
    ["success", 3000],
    ["error", 10000],
  ] as const)("shows %s with its severity for %i ms", (kind, life) => {
    const toasts = render();
    toasts[kind]("Message");

    const [item] = shown();
    expect([...item!.classList]).toContain(`hx-toast-${kind}`);
    expect(text(item!, "summary")).toBe("Message");
    vi.advanceTimersByTime(life - 1);
    expect(shown()).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(shown()).toHaveLength(0);
    expect(toasts.toasts()).toEqual([]);
  });

  it("shows the detail of an error below the summary", () => {
    render().error("Could not connect", "ENOENT");

    const [item] = shown();
    const parts = Array.from(item!.querySelectorAll(".hx-toast-text > *"), (e) => e.textContent);
    expect(parts.map((p) => p?.trim())).toEqual(["Could not connect", "ENOENT"]);
  });

  it("removes a dismissed toast, and one closed by its button", () => {
    const toasts = render();
    const id = toasts.info("first");
    toasts.info("second");
    expect(shown()).toHaveLength(2);

    toasts.dismiss(id);
    expect(shown().map((item) => text(item, "summary"))).toEqual(["second"]);
    shown()[0]!.querySelector("button")!.click();
    expect(shown()).toHaveLength(0);
    expect(toasts.toasts()).toEqual([]);
  });

  it("shows markup of a server as text", () => {
    const markup = '<img src="x" onerror="alert(1)">';
    render().error(markup, `<b>bold</b> ${markup}`);

    const [item] = shown();
    expect(text(item!, "summary")).toBe(markup);
    expect(text(item!, "detail")).toBe(`<b>bold</b> ${markup}`);
    expect(item!.querySelector("img, b")).toBeNull();
  });
});
