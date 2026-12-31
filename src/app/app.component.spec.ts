import { TestBed } from "@angular/core/testing";
import { provideRouter, Router } from "@angular/router";
import { HX_UPDATE_BACKEND, HxUpdateService } from "@gravionlabs/helix-app";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeIpc, type CannedAnswers, type FakeIpc } from "../testing/fake-ipc";
import { layOutForFocus, openDialogs, settleDialogs } from "../testing/dialogs";
import { DEMO_NOW, FLOW, FLOW_ID } from "../testing/sample-data";
import { button, settle, textOf, type } from "../testing/screen";
import { App } from "./app";
import { appConfig } from "./app.config";
import { ConnectionStatusService } from "./core/connection-status.service";
import { DialogService } from "./core/dialog.service";
import { routes } from "./app.routes";

const PAGES = [
  "Manage environments",
  "History",
  "Flows",
  "Suites",
  "Compare",
  "Mocks",
  "Providers",
  "Traces",
  "Prices",
  "Clients",
  "Settings",
];

/** What the shell and the pages these tests open ask for: a workspace with nothing in it. */
const ANSWERS: CannedAnswers = {
  clientRequestsPending: [],
  collectionsTree: { collections: [], requests: [] },
  demoServerPath: null,
  environmentList: [],
  flowList: [],
  historyList: [],
  mcpRegistryAddress: "https://registry.modelcontextprotocol.io",
  messagesQuery: [],
  priceList: [],
  proxySetEnvironment: undefined,
  retentionGet: { maxAgeDays: 30, maxMessages: 100000 },
  serverList: [],
  sessionList: [],
  spansQuery: [],
  testSuiteList: [],
  storageInfo: { databaseBytes: 0, messages: 0, historyEntries: 0 },
  toolDefinitionChanges: [],
  toolPolicyGet: {},
  traceExportConfig: {},
  traceExportStatus: { lastAttemptAt: null, lastSuccessAt: null, lastError: null, exported: 0 },
};

let ipc: FakeIpc;

afterEach(() => {
  if (ipc.unanswered.length > 0) throw new Error(`no answer for: ${ipc.unanswered.join(", ")}`);
});

async function render(layout?: string) {
  if (layout !== undefined) localStorage.setItem("mcp-studio.layout", layout);
  ipc = fakeIpc(ANSWERS);
  TestBed.configureTestingModule({ providers: [provideRouter(routes), ...ipc.providers] });
  const fixture = TestBed.createComponent(App);
  const router = TestBed.inject(Router);
  await router.navigateByUrl("/");
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const find = <T extends HTMLElement = HTMLElement>(selector: string) => {
    const found = page.querySelector<T>(selector);
    if (!found) throw new Error(`nothing matches ${selector}`);
    return found;
  };
  const item = (label: string) => find(`hx-activity-bar button[aria-label="${label}"]`);
  const marked = () =>
    Array.from(page.querySelectorAll('hx-activity-bar [aria-pressed="true"]'), (button) =>
      button.getAttribute("aria-label"),
    );
  const click = async (element: HTMLElement) => {
    element.click();
    await settle(fixture);
  };
  const press = async (element: HTMLElement, key: string) => {
    element.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    await settle(fixture);
  };
  return { fixture, page, router, find, item, marked, click, press };
}

describe("App shell", () => {
  it("lays out toolbar, activity bar, sidebar, content, inspector and status bar", async () => {
    const { find } = await render();

    find("hx-app-shell > app-toolbar");
    find(".hx-app-shell-body > app-activity-bar");
    find(".hx-app-shell-sidebar app-sidebar");
    find("main.hx-app-shell-content app-tabs");
    find("main.hx-app-shell-content router-outlet");
    find(".hx-app-shell-panel app-inspector-panel");
    expect(find("hx-app-shell > app-status-bar").textContent).toContain("connected");
  });

  it("names every item and gives it a tooltip, Settings at the bottom", async () => {
    const { page, find } = await render();

    const buttons = Array.from(page.querySelectorAll("hx-activity-bar button"));
    const names = buttons.map((button) => button.getAttribute("aria-label"));
    expect(names).toEqual(["Servers", ...PAGES]);
    expect(buttons.map((button) => button.getAttribute("title"))).toEqual(names);
    expect(buttons.every((button) => button.querySelector("svg path"))).toBe(true);
    find('.hx-activity-bar-bottom button[aria-label="Settings"]');
  });

  it("opens a page in its tab, marks it, and focuses the tab the next time", async () => {
    const { page, router, item, marked, click } = await render();
    const tabs = () => page.querySelectorAll('app-tabs [role="tab"]').length;
    expect(marked()).toEqual(["Servers"]);

    await click(item("Traces"));
    expect(router.url).toBe("/traces");
    expect(marked()).toEqual(["Traces"]);
    expect(tabs()).toBe(1);

    await click(item("History"));
    await click(item("Traces"));
    expect(router.url).toBe("/traces");
    expect(marked()).toEqual(["Traces"]);
    expect(tabs()).toBe(2);
  });

  it("shows and hides the sidebar with Servers, on a page too", async () => {
    const { find, item, marked, click } = await render();
    const sidebar = () => find(".hx-app-shell-sidebar");

    await click(item("Servers"));
    expect(sidebar().hidden).toBe(true);
    expect(marked()).toEqual([]);

    await click(item("Flows"));
    expect(sidebar().hidden).toBe(true);
    expect(marked()).toEqual(["Flows"]);

    await click(item("Servers"));
    expect(sidebar().hidden).toBe(false);
    expect(marked()).toEqual(["Flows"]);
  });

  it("applies the stored widths and the closed inspector, and switches it", async () => {
    const { page, find, click } = await render(
      '{"sidebar":300,"inspector":500,"inspectorOpen":false}',
    );
    const toggle = () =>
      Array.from(page.querySelectorAll<HTMLButtonElement>("app-toolbar button")).find((button) =>
        button.textContent?.includes("inspector"),
      )!;

    expect(find(".hx-app-shell-sidebar").style.width).toBe("300px");
    expect(page.querySelector("app-inspector-panel")).toBeNull();

    await click(toggle());
    find(".hx-app-shell-panel app-inspector-panel");
    expect(find(".hx-app-shell-panel").style.width).toBe("500px");
    expect(localStorage.getItem("mcp-studio.layout")).toBe(
      '{"sidebar":300,"inspector":500,"inspectorOpen":true}',
    );
  });

  it("sizes both panes with the keyboard within their limits and keeps the sizes", async () => {
    const { find, press } = await render();
    const sidebar = find('[role="separator"][aria-label="Resize sidebar"]');
    const inspector = find('[role="separator"][aria-label="Resize inspector"]');
    expect(sidebar.tabIndex).toBe(0);
    expect(inspector.tabIndex).toBe(0);

    await press(sidebar, "End");
    await press(inspector, "Home");
    expect(localStorage.getItem("mcp-studio.layout")).toBe(
      '{"sidebar":480,"inspector":260,"inspectorOpen":true}',
    );

    await press(sidebar, "Home");
    await press(inspector, "End");
    expect(localStorage.getItem("mcp-studio.layout")).toBe(
      '{"sidebar":180,"inspector":760,"inspectorOpen":true}',
    );
  });

  it("opens with the defaults when the stored layout cannot be read", async () => {
    const { find } = await render("{not json");

    expect(find(".hx-app-shell-sidebar").style.width).toBe("260px");
    expect(find(".hx-app-shell-panel").style.width).toBe("420px");
  });
});

describe("App start", () => {
  it("looks for no update by itself, only when the user asks for it", async () => {
    ipc = fakeIpc(ANSWERS);
    const updates = {
      check: vi.fn().mockResolvedValue(null),
      install: vi.fn(),
      relaunch: vi.fn(),
    };
    TestBed.configureTestingModule({
      providers: [
        ...appConfig.providers,
        ...ipc.providers,
        { provide: HX_UPDATE_BACKEND, useValue: updates },
      ],
    });
    const fixture = TestBed.createComponent(App);
    await settle(fixture);
    // The automatic check of Helix is off too, should something start it.
    await TestBed.inject(HxUpdateService).start();

    expect(updates.check).not.toHaveBeenCalled();

    button(fixture.nativeElement as HTMLElement, "Check for updates").click();
    await settle(fixture);
    expect(updates.check).toHaveBeenCalledOnce();
    expect(updates.install).not.toHaveBeenCalled();
  });
});

describe("App command palette", () => {
  /** The app with the providers of `appConfig`, which has the key listener. */
  async function start(answers: CannedAnswers = {}) {
    layOutForFocus();
    ipc = fakeIpc({ ...ANSWERS, ...answers });
    TestBed.configureTestingModule({ providers: [...appConfig.providers, ...ipc.providers] });
    const fixture = TestBed.createComponent(App);
    // Only an attached element can take the focus and send its keys to the document.
    document.body.append(fixture.nativeElement as HTMLElement);
    const router = TestBed.inject(Router);
    await router.navigateByUrl("/");
    await settle(fixture);
    const press = async (key: string, init: KeyboardEventInit = {}) => {
      const target = document.activeElement ?? document.body;
      target.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, ...init }));
      await settleDialogs(fixture);
    };
    // happy-dom is no Mac, so `Mod` is Ctrl.
    const modK = () => press("k", { code: "KeyK", ctrlKey: true });
    const textField = () => {
      const input = document.createElement("input");
      (fixture.nativeElement as HTMLElement).append(input);
      input.focus();
      return input;
    };
    const palette = () => openDialogs().find((dialog) => dialog.querySelector("[role=combobox]"));
    const options = () =>
      Array.from(palette()?.querySelectorAll("[role=option]") ?? [], (option) => textOf(option));
    const search = async (text: string) => {
      type(palette()!.querySelector("input")!, text);
      await settleDialogs(fixture);
    };
    return { fixture, router, press, modK, textField, palette, options, search };
  }

  afterEach(() => {
    vi.restoreAllMocks();
    TestBed.resetTestingModule();
    document.body.replaceChildren();
  });

  it("opens with Mod+K from a text field, runs the entry of Enter and lists it as recent", async () => {
    const { router, press, modK, textField, palette, options, search } = await start();
    textField();

    await modK();
    const dialog = palette()!;
    expect(dialog.querySelector("[role=listbox]")).not.toBeNull();
    expect(document.activeElement).toBe(dialog.querySelector("[role=combobox]"));
    expect(options()).toContain("Flows");
    expect(options()).not.toContain("Open the command palette");

    await search("flo");
    await press("Enter");
    expect(router.url).toBe("/flows");
    expect(palette()).toBeUndefined();

    await modK();
    expect(options()[0]).toBe("Flows");
    expect(textOf(palette()!)).toContain("Recently used");
    expect(localStorage.getItem("mcp-studio.palette.recent")).toBe('["page:flows"]');
  });

  it("finds a tool of a connected server by typing and opens the playground", async () => {
    const { router, press, modK, palette, options, search } = await start({
      serverList: [
        {
          id: "s1",
          name: "Demo server",
          transport: { type: "stdio", command: "demo", args: [], env: {} },
        } as never,
      ],
      serverDetails: { name: "demo", version: "1", protocolVersion: "x" } as never,
      toolsList: [{ name: "echo_text", title: "Echo" }],
      resourcesList: [],
      resourceTemplatesList: [],
      promptsList: [],
      historyList: [],
    });
    TestBed.inject(ConnectionStatusService).update({ serverId: "s1", state: "connected" });

    await modK();
    expect(palette()).toBeDefined();
    await search("echo_t");
    expect(options()).toHaveLength(1);
    expect(options()[0]).toContain("Demo server");
    await press("Enter");

    expect(router.url).toBe("/servers/s1/tools/echo_text");
  });

  it("opens the run panel of a flow with its Run entry, also a second time", async () => {
    const { fixture, router, press, modK, search } = await start({
      flowList: [{ id: FLOW_ID, flow: FLOW, updatedAt: DEMO_NOW }],
      flowRunList: [],
    });
    const page = fixture.nativeElement as HTMLElement;
    const choose = async () => {
      await modK();
      await search(`Run ${FLOW.name}`);
      await press("Enter");
      await settle(fixture);
    };

    await choose();
    expect(textOf(page.querySelector("app-flow-run h3")!)).toBe(`Run ${FLOW.name}`);
    expect(router.url).toBe("/flows");

    button(page, "Hide run").click();
    await settle(fixture);
    await choose();
    expect(page.querySelector("app-flow-run")).not.toBeNull();
    expect(ipc.calls.filter((call) => call.command === "flowRunStart")).toEqual([]);
  });

  it("disconnects and connects a server without leaving the page, and finds its tools again", async () => {
    const status = (state: string) => ipc.emit("mcp://status", { serverId: "s1", state });
    const { router, press, modK, options, search } = await start({
      serverList: [
        {
          id: "s1",
          name: "Demo server",
          transport: { type: "stdio", command: "demo", args: [], env: {} },
        } as never,
      ],
      serverConnect: () => status("connected") as never,
      serverDisconnect: () => status("disconnected") as never,
      serverDetails: { name: "demo", version: "1", protocolVersion: "x" } as never,
      toolsList: [{ name: "echo_text", title: "Echo" }],
      resourcesList: [],
      resourceTemplatesList: [],
      promptsList: [],
    });
    await router.navigateByUrl("/flows");
    status("connected");

    await modK();
    await search("connect demo");
    expect(options()).toEqual([expect.stringContaining("Disconnect Demo server")]);
    await press("Enter");
    expect(ipc.calls.filter((call) => call.command === "serverDisconnect")).toHaveLength(1);

    await modK();
    await search("connect demo");
    expect(options()).toEqual([expect.stringMatching(/^Connect Demo server/)]);
    await press("Enter");
    expect(ipc.calls.filter((call) => call.command === "serverConnect")).toHaveLength(1);
    expect(router.url).toBe("/flows");

    await modK();
    await search("echo_t");
    expect(options()).toEqual([expect.stringContaining("Echo")]);
  });

  it("opens the shortcuts page with ?, but types it in a text field", async () => {
    const { fixture, router, press, textField } = await start();
    const input = textField();

    await press("?", { shiftKey: true });
    expect(router.url).toBe("/");

    input.blur();
    await press("?", { shiftKey: true });
    await settle(fixture);
    expect(textOf((fixture.nativeElement as HTMLElement).querySelector("h1")!)).toContain(
      "Keyboard shortcuts",
    );
  });

  it("lists the command in the palette, and runs a changed key instead of the old one", async () => {
    localStorage.setItem("mcp-studio.shortcuts", '{"palette:open":"Mod+J","page:flows":"Alt+F"}');
    const { modK, press, palette, options } = await start();

    await modK();
    expect(palette()).toBeUndefined();

    await press("j", { code: "KeyJ", ctrlKey: true });
    expect(options()).toContainEqual(expect.stringContaining("Keyboard shortcuts"));
    expect(options()).toContainEqual(expect.stringMatching(/Flows.*Alt.*F$/));
  });

  it("closes with Escape", async () => {
    const { press, modK, palette } = await start();

    await modK();
    await press("Escape", { keyCode: 27 });

    expect(palette()).toBeUndefined();
  });

  const recorded = {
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
  } as const;
  const inspected: CannedAnswers = {
    messagesQuery: [recorded],
    messageOutputCheck: { status: "notChecked" },
    sessionUsage: {
      calls: 0,
      argumentTokens: 0,
      resultTokens: 0,
      definitionTokens: 0,
      tokenSource: "estimate",
      cost: null,
    },
  };
  const selected = () => document.querySelectorAll("app-inspector-panel .detail-head").length;

  it("selects a message with J, but types the letter in a text field and a select", async () => {
    const { press, textField } = await start(inspected);

    textField();
    await press("j", { code: "KeyJ" });
    expect(selected()).toBe(0);

    document.querySelector<HTMLElement>("app-inspector-panel .hx-select-trigger")!.focus();
    await press("j", { code: "KeyJ" });
    expect(selected()).toBe(0);

    (document.activeElement as HTMLElement).blur();
    await press("j", { code: "KeyJ" });
    expect(selected()).toBe(1);
  });

  it("puts the focus in the payload search of a hidden inspector, from the palette too", async () => {
    localStorage.setItem("mcp-studio.layout", '{"inspectorOpen":false}');
    const { fixture, press, modK, palette, search } = await start();
    const field = () => document.querySelector('[aria-label="Search payloads"]');
    expect(field()).toBeNull();

    await modK();
    await search("payloads");
    await press("Enter");
    await settle(fixture);

    expect(palette()).toBeUndefined();
    expect(field()).not.toBeNull();
    expect(document.activeElement).toBe(field());

    (document.activeElement as HTMLElement).blur();
    await press("F", { code: "KeyF", ctrlKey: true, shiftKey: true });
    await settle(fixture);
    expect(document.activeElement).toBe(field());
  });

  it("opens nothing above a modal dialog", async () => {
    const { fixture, modK, palette } = await start();
    const question = () => document.querySelector('[role=alertdialog][aria-modal="true"]');
    void TestBed.inject(DialogService).confirm("Delete it?");
    await settleDialogs(fixture);
    expect(question()).not.toBeNull();

    await modK();

    expect(palette()).toBeUndefined();
    expect(question()).not.toBeNull();
  });
});
