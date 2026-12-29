import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, choose as select, settle, textOf } from "../../../testing/screen";
import type { Mock, ProxyInfo } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { FileDialogService } from "../../core/file-dialog.service";
import { ToastService } from "../../core/toast.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { MocksPage } from "./mocks-page";

const shop: Mock = {
  id: "m1",
  name: "Shop",
  url: "http://127.0.0.1:38465/mock/Shop",
  createdAt: 1,
  responses: 3,
  handshakes: [{ method: "server/discover", protocolVersion: null, client: null }],
  options: { unmatched: "error", latency: false },
};

const proxy: ProxyInfo = {
  controlPort: 4000,
  proxyBinary: "/opt/mcp-studio-proxy",
  discoveryFile: "/data/proxy.json",
  httpPort: 38465,
};

function choose(page: HTMLElement, label: string, value: string): void {
  const select = page.querySelector<HTMLSelectElement>(`select[aria-label="${label}"]`);
  if (!select) throw new Error(`no choice "${label}"`);
  select.value = value;
  select.dispatchEvent(new Event("change"));
}

async function open(canned: CannedAnswers, confirm = true, path: string | null = null) {
  const ipc = fakeIpc({ proxyInfo: proxy, ...canned });
  const pickSavePath = vi.fn((_name: string) => Promise.resolve(path));
  TestBed.configureTestingModule({
    providers: [
      provideRouter([]),
      ...ipc.providers,
      { provide: DialogService, useValue: { confirm: () => Promise.resolve(confirm) } },
      {
        provide: FileDialogService,
        useValue: { pickSavePath, pickOpenPath: () => Promise.resolve(path) },
      },
    ],
  });
  const fixture = TestBed.createComponent(MocksPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const press = async (label: string) => {
    button(page, label).click();
    await settle(fixture);
  };
  const called = (command: string) => ipc.calls.filter((call) => call.command === command);
  const pick = async (label: string, value: string) => {
    choose(page, label, value);
    await settle(fixture);
  };
  const toasts = () =>
    TestBed.inject(ToastService)
      .toasts()
      .map(({ message, detail }) => `${message} ${detail ?? ""}`.trim());
  return { fixture, page, press, pick, called, pickSavePath, toasts };
}

describe("the Mocks page", () => {
  it("lists a mock with its address and handshake", async () => {
    const { page } = await open({ mockList: [shop] });

    const row = textOf(page.querySelector(".mock") as HTMLElement);
    expect(row).toContain("Shop");
    expect(row).toContain(shop.url);
    expect(row).toContain("server/discover");
  });

  it("leads to the options of a mock", async () => {
    const { page } = await open({ mockList: [shop] });

    expect(button(page, "Options").getAttribute("href")).toBe("/mocks/m1");
  });

  it("shows the client configuration of a mock for stdio and for HTTP", async () => {
    const { fixture, page, pick } = await open({ mockList: [shop] });
    const snippet = () => page.querySelector("pre")?.textContent;
    expect(snippet()).toBe("claude mcp add Shop -- /opt/mcp-studio-proxy --mock Shop");

    await pick("Transport", "http");
    expect(snippet()).toBe(`claude mcp add --transport http Shop ${shop.url}`);

    await select(fixture, page, "Client", "OpenCode");
    expect(snippet()).toContain(`"url": "${shop.url}"`);
  });

  it("offers HTTP when the proxy program was not found", async () => {
    const { page, pick } = await open({
      mockList: [shop],
      proxyInfo: { ...proxy, proxyBinary: null },
    });
    expect(textOf(page)).toContain("program was not found");

    await pick("Transport", "http");
    expect(page.querySelector("pre")?.textContent).toContain(shop.url);
  });

  it("says when there is no mock or no handshake", async () => {
    const { page } = await open({ mockList: [] });
    expect(textOf(page)).toContain("There is no mock.");

    TestBed.resetTestingModule();
    const without = await open({ mockList: [{ ...shop, handshakes: [] }] });
    expect(textOf(without.page)).toContain("none recorded");
  });

  it("removes a mock after the confirmation and lists again", async () => {
    let mocks = [shop];
    const { page, press, called } = await open({
      mockList: () => mocks,
      mockRemove: () => {
        mocks = [];
      },
    });

    const tabs = TestBed.inject(WorkspaceTabsService);
    tabs.open({ id: "mock:m1", title: "Mock Shop", route: "/mocks/m1" });

    await press("Remove");

    expect(called("mockRemove")[0]?.args).toEqual(["m1"]);
    expect(tabs.tabs().map((tab) => tab.id)).toEqual(["mocks"]);
    expect(textOf(page)).toContain("There is no mock.");
  });

  it("keeps the mock when the removal is not confirmed", async () => {
    const { press, called } = await open({ mockList: [shop] }, false);

    await press("Remove");

    expect(called("mockRemove")).toEqual([]);
  });

  it("exports a mock to the chosen file", async () => {
    const { press, called, pickSavePath, toasts } = await open(
      { mockList: [shop], mockExport: undefined },
      true,
      "/tmp/shop.json",
    );

    await press("Export…");

    expect(pickSavePath.mock.calls[0]?.[0]).toBe("shop.mock.json");
    expect(called("mockExport")[0]?.args).toEqual(["m1", "/tmp/shop.json"]);
    expect(toasts()).toEqual(["Mock exported"]);
  });

  it("imports a mock, says its name and lists it", async () => {
    let mocks = [shop];
    const { page, press, called, toasts } = await open(
      {
        mockList: () => mocks,
        mockImport: () => {
          const imported = { ...shop, id: "m2", name: "Shop 2" };
          mocks = [shop, imported];
          return imported;
        },
      },
      true,
      "/tmp/shop.json",
    );

    await press("Import mock…");

    expect(called("mockImport")[0]?.args).toEqual(["/tmp/shop.json"]);
    expect(toasts()).toEqual(["Mock imported as Shop 2"]);
    expect(Array.from(page.querySelectorAll(".mock strong"), textOf)).toEqual(["Shop", "Shop 2"]);
  });

  it("does nothing when the file picker is cancelled", async () => {
    const { press, called, toasts } = await open({ mockList: [shop] });

    await press("Export…");
    await press("Import mock…");

    expect(called("mockExport")).toEqual([]);
    expect(called("mockImport")).toEqual([]);
    expect(toasts()).toEqual([]);
  });

  it("says why a mock was not exported or imported", async () => {
    const fail = (reason: string) => () => {
      throw new Error(reason);
    };
    const { page, press, toasts } = await open(
      { mockList: [shop], mockExport: fail("disk is full"), mockImport: fail("another format") },
      true,
      "/tmp/shop.json",
    );

    await press("Export…");
    await press("Import mock…");

    expect(toasts().join()).toContain("disk is full");
    expect(toasts().join()).toContain("another format");
    expect(button(page, "Import mock…").hasAttribute("disabled")).toBe(false);
  });

  it("shows why the list cannot be loaded", async () => {
    const { page } = await open({
      mockList: () => {
        throw new Error("database is gone");
      },
    });

    expect(page.querySelector(".problem")?.textContent).toContain("database is gone");
  });
});
