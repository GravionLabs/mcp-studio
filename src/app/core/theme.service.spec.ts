import { Injector, computed, runInInjectionContext, signal } from "@angular/core";
import { HxTheme, type HxColorMode } from "@gravionlabs/helix-ui";
import { describe, expect, it } from "vitest";
import { memoryStore } from "./storage";
import { ThemeService, initialColorMode } from "./theme.service";

describe("initialColorMode", () => {
  it("keeps an old light choice", () => {
    expect(initialColorMode(memoryStore({ "mcp-studio.theme": "light" }))).toBe("light");
  });

  it("keeps an old dark choice", () => {
    expect(initialColorMode(memoryStore({ "mcp-studio.theme": "dark" }))).toBe("dark");
  });

  it("falls back to dark for garbage", () => {
    expect(initialColorMode(memoryStore({ "mcp-studio.theme": "purple" }))).toBe("dark");
    expect(initialColorMode(memoryStore({ "mcp-studio.theme": "" }))).toBe("dark");
  });

  it("falls back to dark when nothing is stored", () => {
    expect(initialColorMode(memoryStore())).toBe("dark");
  });
});

/** Stands in for `HxTheme`: `system` resolves to `osDark`. */
class FakeHxTheme {
  readonly calls: HxColorMode[] = [];
  readonly osDark = signal(false);
  private readonly _mode = signal<HxColorMode>("dark");
  readonly mode = this._mode.asReadonly();
  readonly dark = computed(() =>
    this._mode() === "system" ? this.osDark() : this._mode() === "dark",
  );

  setMode(mode: HxColorMode): void {
    this.calls.push(mode);
    this._mode.set(mode);
  }
}

function create() {
  const hx = new FakeHxTheme();
  const injector = Injector.create({ providers: [{ provide: HxTheme, useValue: hx }] });
  return { hx, service: runInInjectionContext(injector, () => new ThemeService()) };
}

describe("ThemeService", () => {
  it("follows the mode of HxTheme", () => {
    const { hx, service } = create();
    expect(service.theme()).toBe("dark");
    expect(service.isDark()).toBe(true);
    hx.setMode("light");
    expect(service.theme()).toBe("light");
    expect(service.isDark()).toBe(false);
  });

  it("resolves the mode system to the OS setting", () => {
    const { hx, service } = create();
    service.setMode("system");
    expect(service.mode()).toBe("system");
    expect(service.theme()).toBe("light");
    hx.osDark.set(true);
    expect(service.theme()).toBe("dark");
    expect(service.isDark()).toBe(true);
  });

  it("set() calls setMode", () => {
    const { hx, service } = create();
    service.set("light");
    service.set("dark");
    expect(hx.calls).toEqual(["light", "dark"]);
  });

  it("toggle() switches to the opposite of what is shown", () => {
    const { hx, service } = create();
    service.toggle();
    expect(hx.calls).toEqual(["light"]);
    expect(service.theme()).toBe("light");
    service.setMode("system");
    hx.osDark.set(true);
    service.toggle();
    expect(hx.calls.at(-1)).toBe("light");
    service.toggle();
    expect(hx.calls.at(-1)).toBe("dark");
  });
});
