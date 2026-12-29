import { TestBed } from "@angular/core/testing";
import { provideRouter, Router } from "@angular/router";
import { HX_UPDATE_BACKEND, HxUpdateService } from "@gravionlabs/helix-app";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fakeIpc, type CannedAnswers, type FakeIpc } from "../testing/fake-ipc";
import { button, settle } from "../testing/screen";
import { App } from "./app";
import { appConfig } from "./app.config";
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
  messagesQuery: [],
  priceList: [],
  proxySetEnvironment: undefined,
  serverList: [],
  sessionList: [],
  spansQuery: [],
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
