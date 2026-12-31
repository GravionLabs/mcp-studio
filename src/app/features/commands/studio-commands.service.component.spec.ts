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
import { InspectorStore } from "../inspector/inspector.store";
import { PlaygroundRunner } from "../playground/playground-runner";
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
    inspector: TestBed.inject(InspectorStore),
    playground: TestBed.inject(PlaygroundRunner),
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

  it("runs the tool of the playground that is open", () => {
    const { registry, playground } = start();
    const open = { canRun: () => true, run: vi.fn() };
    expect(registry.execute("playground:run")).toBe(false);

    playground.set(open);

    expect(registry.execute("playground:run")).toBe(true);
    expect(open.run).toHaveBeenCalledOnce();
  });

  it("steps only through a shown inspector with messages", () => {
    const { registry, inspector, layout } = start();
    expect(registry.isEnabled("inspector:next")).toBe(false);

    inspector.receive({
      id: 1,
      sessionId: "sess",
      serverId: "srv",
      direction: "out",
      jsonrpcId: "1",
      method: "ping",
      payload: "{}",
      bytes: 2,
      isError: false,
      ts: 0,
      durationMs: null,
      tokens: null,
      tokenSource: null,
      spanId: null,
      mark: null,
    });
    registry.execute("inspector:next");
    expect(inspector.selectedIds()).toEqual([1]);

    layout.toggleInspector();
    expect(registry.isEnabled("inspector:next")).toBe(false);
    expect(registry.isEnabled("inspector:previous")).toBe(false);
  });

  it("shows a hidden inspector for its search, and leaves a shown one", () => {
    const { registry, inspector, layout } = start({
      "mcp-studio.layout": '{"inspectorOpen":false}',
    });

    registry.execute("inspector:search");
    expect(layout.inspectorOpen()).toBe(true);
    expect(inspector.searchFocusWanted()).toBe(true);

    registry.execute("inspector:search");
    expect(layout.inspectorOpen()).toBe(true);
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
        flowList: [],
        testSuiteList: [],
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

  describe("flows and suites", () => {
    const flow = (id: string, name: string) => ({ id, flow: { name } });
    const suite = (id: string, serverId: string) => ({ id, serverId, name: id });
    const settle = async () => {
      await new Promise((resolve) => setTimeout(resolve, 0));
      TestBed.tick();
    };

    async function withServers(answers: CannedAnswers) {
      const app = start(
        {},
        {
          serverList: [
            { id: "a", name: "Alpha" },
            { id: "b", name: "Beta" },
          ] as ServerDefinition[],
          ...answers,
        },
      );
      await TestBed.inject(ServersStore).load();
      const ids = () =>
        app.registry
          .commands()
          .map((c) => c.id)
          .filter((id) => /^(flow|flow-run|suite):/.test(id))
          .sort();
      const open = async () => {
        app.palette.open();
        await settle();
      };
      const toasts = () => TestBed.inject(ToastService).toasts();
      return { ...app, ids, open, toasts };
    }

    it("reads them at each opening and keeps the known ones until the answer is there", async () => {
      let flows: unknown = [flow("f1", "One")];
      const { ids, open, palette } = await withServers({
        flowList: () => flows as never,
        testSuiteList: (serverId) => [suite(`s-${String(serverId)}`, String(serverId))] as never,
      });

      await open();
      expect(ids()).toEqual(["flow-run:f1", "flow:f1", "suite:s-a", "suite:s-b"]);

      palette.close();
      flows = new Promise(() => undefined);
      await open();
      expect(ids()).toEqual(["flow-run:f1", "flow:f1", "suite:s-a", "suite:s-b"]);

      palette.close();
      flows = [flow("f2", "Two")];
      await open();
      expect(ids()).toEqual(["flow-run:f2", "flow:f2", "suite:s-a", "suite:s-b"]);
    });

    it("keeps the known entries of a failed read, updates the others and says it once", async () => {
      let broken = false;
      const fail = () => Promise.reject(new Error("no disk"));
      const { ids, open, palette, toasts } = await withServers({
        flowList: () => (broken ? fail() : ([flow("f1", "One")] as never)),
        testSuiteList: (serverId) =>
          broken && serverId === "a"
            ? fail()
            : ([suite(`s-${String(serverId)}${broken ? "-new" : ""}`, String(serverId))] as never),
      });
      await open();

      palette.close();
      broken = true;
      await open();

      expect(ids()).toEqual(["flow-run:f1", "flow:f1", "suite:s-a", "suite:s-b-new"]);
      expect(toasts().map((t) => [t.message, t.detail])).toEqual([
        ["Could not load the flows, the test suites of Alpha", "no disk"],
      ]);
    });

    it("ignores the answer of an older opening that arrives late", async () => {
      const answers: ((flows: unknown) => void)[] = [];
      const { ids, open, palette } = await withServers({
        flowList: () => new Promise((resolve) => answers.push(resolve)) as never,
        testSuiteList: [],
      });
      await open();
      palette.close();
      await open();

      answers[1]!([flow("new", "New")]);
      await settle();
      answers[0]!([flow("old", "Old")]);
      await settle();

      expect(ids()).toEqual(["flow-run:new", "flow:new"]);
    });
  });
});
