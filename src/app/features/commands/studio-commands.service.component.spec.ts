import { TestBed } from "@angular/core/testing";
import { Router } from "@angular/router";
import { HxCommandRegistry, HxPaletteRegistry, HxShortcutRegistry } from "@gravionlabs/helix-app";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc, type CannedAnswers } from "../../../testing/fake-ipc";
import type { ServerDefinition } from "../../core/bindings";
import { ConnectionStatusService } from "../../core/connection-status.service";
import { KEY_VALUE_STORE, memoryStore } from "../../core/storage";
import { ThemeService } from "../../core/theme.service";
import { ToastService } from "../../core/toast.service";
import { PaneLayoutService } from "../../ui/pane-layout.service";
import { ServersStore } from "../servers/servers.store";
import { StudioCommands } from "./studio-commands.service";

const KEY = "mcp-studio.palette.recent";

function start(initial: Record<string, string> = {}, answers: CannedAnswers = {}) {
  const store = memoryStore(initial);
  const router = { navigateByUrl: vi.fn() };
  const theme = { toggle: vi.fn() };
  const ipc = fakeIpc(answers);
  TestBed.configureTestingModule({
    providers: [
      ...ipc.providers,
      { provide: KEY_VALUE_STORE, useValue: store },
      { provide: Router, useValue: router },
      { provide: ThemeService, useValue: theme },
    ],
  });
  const service = TestBed.inject(StudioCommands);
  TestBed.tick();
  return {
    ipc,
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

  it("loads the tools of connected servers when the palette opens and follows the stores", async () => {
    let name = "Alpha";
    const servers = () => [
      { id: "a", name } as ServerDefinition,
      { id: "broken", name: "Broken" } as ServerDefinition,
      { id: "off", name: "Off" } as ServerDefinition,
    ];
    const { ipc, registry, palette } = start(
      {},
      {
        serverList: servers,
        serverRemove: undefined,
        serverDetails: (id) =>
          id === "broken" ? Promise.reject(new Error("no")) : ({ name: id } as never),
        toolsList: [{ name: "echo" }],
        resourcesList: [],
        resourceTemplatesList: [],
        promptsList: [],
      },
    );
    const store = TestBed.inject(ServersStore);
    const status = TestBed.inject(ConnectionStatusService);
    const settle = async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
      TestBed.tick();
    };
    const tools = () =>
      registry
        .commands()
        .filter((c) => c.id.startsWith("tool:"))
        .map((c) => [c.id, c.detail]);
    await store.load();
    status.update({ serverId: "a", state: "connected" });
    status.update({ serverId: "broken", state: "connected" });
    await settle();
    expect(ipc.calls.filter((c) => c.command === "serverDetails")).toEqual([]);

    palette.open();
    await settle();

    expect(tools()).toEqual([["tool:a:echo", "Alpha"]]);
    expect(ipc.calls.filter((c) => c.command === "serverDetails").map((c) => c.args[0])).toEqual([
      "a",
      "broken",
    ]);

    name = "Renamed";
    await store.load();
    await settle();
    expect(registry.get("server:a")?.title).toBe("Renamed");
    expect(tools()).toEqual([["tool:a:echo", "Renamed"]]);

    status.update({ serverId: "a", state: "disconnected" });
    await settle();
    expect(tools()).toEqual([]);
    expect(registry.get("server:a")).toBeDefined();

    await store.remove("a");
    await settle();
    expect(registry.get("server:a")).toBeUndefined();
  });

  it("connects through ServerConnection: none while signing in, and a failure is a toast", async () => {
    let signedIn!: () => void;
    const { ipc, registry, router } = start(
      {},
      {
        serverList: [{ id: "a", name: "Alpha", oauth: true } as ServerDefinition],
        oauthStatus: false,
        oauthSignIn: () => new Promise<void>((resolve) => (signedIn = resolve)),
        serverConnect: () => Promise.reject(new Error("no")),
      },
    );
    const settle = async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
      TestBed.tick();
    };
    const listed = () => ["connect:a", "disconnect:a"].map((id) => registry.get(id)!.enabled!());
    await TestBed.inject(ServersStore).load();
    await settle();
    expect(listed()).toEqual([true, false]);

    registry.execute("connect:a");
    await settle();
    expect(listed()).toEqual([false, false]);

    signedIn();
    await settle();
    expect(listed()).toEqual([true, false]);
    expect(ipc.calls.map((call) => call.command).slice(-3)).toEqual([
      "oauthStatus",
      "oauthSignIn",
      "serverConnect",
    ]);
    expect(TestBed.inject(ToastService).toasts()).toContainEqual(
      expect.objectContaining({ message: expect.stringContaining("Could not connect") }),
    );
    expect(router.navigateByUrl).not.toHaveBeenCalled();
  });
});
