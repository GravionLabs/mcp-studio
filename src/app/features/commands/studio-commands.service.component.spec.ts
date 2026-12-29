import { TestBed } from "@angular/core/testing";
import { Router } from "@angular/router";
import { HxCommandRegistry, HxPaletteRegistry, HxShortcutRegistry } from "@gravionlabs/helix-app";
import { describe, expect, it, vi } from "vitest";
import { KEY_VALUE_STORE, memoryStore } from "../../core/storage";
import { ThemeService } from "../../core/theme.service";
import { PaneLayoutService } from "../../ui/pane-layout.service";
import { StudioCommands } from "./studio-commands.service";

const KEY = "mcp-studio.palette.recent";

function start(initial: Record<string, string> = {}) {
  const store = memoryStore(initial);
  const router = { navigateByUrl: vi.fn() };
  const theme = { toggle: vi.fn() };
  TestBed.configureTestingModule({
    providers: [
      { provide: KEY_VALUE_STORE, useValue: store },
      { provide: Router, useValue: router },
      { provide: ThemeService, useValue: theme },
    ],
  });
  const service = TestBed.inject(StudioCommands);
  TestBed.tick();
  return {
    service,
    store,
    router,
    theme,
    registry: TestBed.inject(HxCommandRegistry),
    palette: TestBed.inject(HxPaletteRegistry),
    shortcuts: TestBed.inject(HxShortcutRegistry),
    layout: TestBed.inject(PaneLayoutService),
  };
}

describe("StudioCommands", () => {
  it("registers its list and runs the entries on the router, the theme and the inspector", () => {
    const { service, registry, router, theme, layout } = start();
    const open = layout.inspectorOpen();

    registry.execute("page:flows");
    registry.execute("action:theme");
    registry.execute("action:inspector");

    expect(registry.commands()).toEqual(service.fixed);
    expect(router.navigateByUrl).toHaveBeenCalledWith("/flows");
    expect(theme.toggle).toHaveBeenCalledOnce();
    expect(layout.inspectorOpen()).toBe(!open);
  });

  it("starts with the stored recent list and saves what changes", () => {
    const { palette, store } = start({ [KEY]: '["page:mocks"]' });
    expect(palette.recent()).toEqual(["page:mocks"]);

    palette.recent.set(["page:flows", "page:mocks"]);
    TestBed.tick();

    expect(store.get(KEY)).toBe('["page:flows","page:mocks"]');
  });

  it("starts with the stored keys and saves what changes", () => {
    const key = "mcp-studio.shortcuts";
    const { shortcuts, store } = start({ [key]: '{"palette:open":"Mod+J"}' });
    expect(shortcuts.bindingOf("palette:open")).toBe("Mod+J");

    shortcuts.assign("page:shortcuts", "");
    TestBed.tick();

    expect(store.get(key)).toBe('{"palette:open":"Mod+J","page:shortcuts":""}');
  });

  it("starts empty from a broken stored value", () => {
    expect(start({ [KEY]: "{not json" }).palette.recent()).toEqual([]);
  });
});
