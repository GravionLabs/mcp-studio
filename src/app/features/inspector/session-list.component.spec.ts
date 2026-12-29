import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { DialogService } from "../../core/dialog.service";
import { FileDialogService } from "../../core/file-dialog.service";
import { ToastService } from "../../core/toast.service";
import { InspectorPanel } from "./inspector-panel";

const HOSTILE = '<img src="x" onerror="alert(1)">';

const imported = {
  id: "imp",
  origin: "imported",
  startedAt: 1000,
  endedAt: 2000,
  messages: 1,
  serverName: HOSTILE,
  fileName: "given.json",
};

const recorded = { ...imported, id: "rec", origin: "studio", serverName: "W", fileName: null };

const row = {
  id: 1,
  sessionId: "imp",
  serverId: "",
  direction: "in" as const,
  jsonrpcId: "1",
  method: "notifications/message",
  payload: JSON.stringify({ params: { data: HOSTILE } }),
  bytes: 2,
  isError: false,
  ts: 0,
  durationMs: null,
  tokens: 3,
  tokenSource: "estimate" as const,
  spanId: null,
  mark: null,
};

async function open(
  canned: CannedAnswers = {},
  confirm = true,
  path: string | null = null,
  name: string | null = "shop",
) {
  const ipc = fakeIpc({
    messagesQuery: [row],
    serverList: [],
    pricesList: [],
    sessionList: [recorded, imported],
    sessionRemove: undefined,
    sessionUsage: () => {
      throw new Error("not needed");
    },
    ...canned,
  });
  TestBed.configureTestingModule({
    providers: [
      provideRouter([]),
      ...ipc.providers,
      {
        provide: DialogService,
        useValue: {
          confirm: () => Promise.resolve(confirm),
          prompt: () => Promise.resolve(name),
        },
      },
      { provide: FileDialogService, useValue: { pickOpenPath: () => Promise.resolve(path) } },
    ],
  });
  const fixture = TestBed.createComponent(InspectorPanel);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  // The dialog of the list is in an overlay outside the component, and in front of the page.
  const press = async (label: string) => {
    button(document.querySelector<HTMLElement>("[role=dialog]") ?? page, label).click();
    await settle(fixture);
  };
  const click = async (selector: string) => {
    page.querySelector<HTMLElement>(selector)?.click();
    await settle(fixture);
  };
  const called = (command: string) => ipc.calls.filter((call) => call.command === command);
  return { ipc, page, press, click, called };
}

describe("sessions of a mock in the inspector", () => {
  const ofMock = { ...recorded, id: "mocked", origin: "mock", serverName: "Shop" };
  const request = {
    ...row,
    sessionId: "mocked",
    direction: "out" as const,
    method: "prompts/list",
    payload: "{}",
    mark: "noMatch" as const,
  };

  it("have the name of the mock and mark a request without a recorded response", async () => {
    const { page, click } = await open({ sessionList: [ofMock], messagesQuery: [request] });

    expect(page.querySelector(".msg .serverless")?.getAttribute("title")).toBe("mock Shop");
    expect(textOf(page.querySelector(".msg .mark") as HTMLElement)).toBe("no match");

    await click(".msg");
    const detail = textOf(page.querySelector(".detail") as HTMLElement);
    expect(detail).toContain("mock Shop");
    expect(detail).toContain("no match");
  });

  it("are listed with only the action to open them", async () => {
    const { press } = await open({ sessionList: [ofMock], messagesQuery: [] });

    await press("Sessions…");

    const entry = document.querySelector("[role=dialog] .session") as HTMLElement;
    expect(textOf(entry)).toContain("mock Shop");
    expect(Array.from(entry.querySelectorAll("button"), textOf)).toEqual(["Open"]);
  });
});

describe("imported sessions in the inspector", () => {
  it("marks their messages and shows the texts of the file as text", async () => {
    const { page, click } = await open();
    expect(page.querySelector(".msg .serverless")?.getAttribute("title")).toContain("given.json");

    await click(".msg");

    const detail = page.querySelector(".detail") as HTMLElement;
    expect(textOf(detail)).toContain(`imported from given.json · server ${HOSTILE}`);
    expect(detail.querySelector("pre")?.textContent).toContain("onerror");
    expect(page.querySelector("img")).toBeNull();
    expect(Array.from(detail.querySelectorAll("button"), textOf)).toEqual([
      "Count exactly",
      "Copy JSON",
    ]);
  });

  it("imports the chosen file and shows its session", async () => {
    const { page, press, called } = await open(
      { sessionImport: imported },
      true,
      "/tmp/given.json",
    );

    await press("Import session…");

    expect(called("sessionImport")[0]?.args).toEqual(["/tmp/given.json"]);
    expect(textOf(page)).toContain("Showing imported from given.json");
    expect(called("messagesQuery").at(-1)?.args[0]).toMatchObject({ sessionId: "imp" });

    await press("Show all sessions");
    expect(textOf(page)).not.toContain("Showing");
  });

  it("imports nothing when the file picker is cancelled", async () => {
    const { press, called } = await open();

    await press("Import session…");

    expect(called("sessionImport")).toEqual([]);
  });

  it("lists all sessions and offers to remove only the imported one", async () => {
    const { page, press, called } = await open();

    await press("Sessions…");

    const rows = Array.from(document.querySelectorAll("[role=dialog] .session"), textOf);
    expect(rows).toHaveLength(2);
    expect(rows[0]).not.toContain("Remove");
    expect(rows[1]).toContain(`imported from given.json · server ${HOSTILE}`);
    expect(page.querySelector("img")).toBeNull();

    await press("Remove");
    expect(called("sessionRemove")[0]?.args).toEqual(["imp"]);
  });

  it("keeps the session when the removal is not confirmed", async () => {
    const { press, called } = await open({}, false);

    await press("Sessions…");
    await press("Remove");

    expect(called("sessionRemove")).toEqual([]);
  });

  it("makes a mock of every session and says where it is served", async () => {
    const url = "http://127.0.0.1:38465/mock/shop";
    const { press, called } = await open({
      mockCreate: { id: "m", name: "shop", url, createdAt: 1, responses: 1, handshakes: [] },
    });
    await press("Sessions…");

    const buttons = Array.from(document.querySelectorAll("[role=dialog] button")).filter(
      (b) => textOf(b) === "Create mock…",
    );
    expect(buttons).toHaveLength(2);
    await press("Create mock…");

    expect(called("mockCreate")[0]?.args).toEqual(["rec", "shop"]);
    expect(TestBed.inject(ToastService).toasts().at(-1)?.message).toContain(url);
  });

  it("makes no mock when the name is not given", async () => {
    const { press, called } = await open({}, true, null, null);

    await press("Sessions…");
    await press("Create mock…");

    expect(called("mockCreate")).toEqual([]);
  });

  it("passes an empty name on to be refused", async () => {
    const { press, called } = await open(
      {
        mockCreate: () => {
          throw new Error("enter a name for the mock");
        },
      },
      true,
      null,
      "",
    );

    await press("Sessions…");
    await press("Create mock…");

    expect(called("mockCreate")[0]?.args).toEqual(["rec", ""]);
    expect(JSON.stringify(TestBed.inject(ToastService).toasts().at(-1))).toContain("enter a name");
  });

  it("loads the mocks again after making one", async () => {
    const { press, called } = await open({
      mockCreate: { id: "m", name: "shop", url: "u", createdAt: 1, responses: 1, handshakes: [] },
      mockList: [],
    });

    await press("Sessions…");
    await press("Create mock…");

    expect(called("mockList")).toHaveLength(1);
  });

  it("says why a mock is refused", async () => {
    const { press } = await open({
      mockCreate: () => {
        throw new Error('there is already a mock named "shop"');
      },
    });

    await press("Sessions…");
    await press("Create mock…");

    const toast = TestBed.inject(ToastService).toasts().at(-1);
    expect(JSON.stringify(toast)).toContain("already a mock named");
  });

  it("opens a session of the list and closes it", async () => {
    const { page, press, called } = await open();

    await press("Sessions…");
    await press("Open");

    expect(page.querySelector("app-session-list")).toBeNull();
    expect(called("messagesQuery").at(-1)?.args[0]).toMatchObject({ sessionId: "rec" });
  });
});

describe.each([
  { opener: "Sessions…", title: "Sessions" },
  { opener: "Export session…", title: "Export session" },
])("the dialog behind $opener", ({ opener, title }) => {
  it.each(["Escape", "Close"])(
    "holds the focus, closes with %s and returns the focus",
    async (way) => {
      const { page, press } = await open({ sessionExportRules: { patterns: [], paths: [] } });
      const trigger = button(page, opener);
      trigger.focus();
      await press(opener);

      const dialog = document.querySelector<HTMLElement>("[role=dialog]")!;
      expect(textOf(dialog)).toContain(title);
      expect(dialog.getAttribute("aria-modal")).toBe("true");
      expect(dialog.contains(document.activeElement)).toBe(true);

      if (way === "Escape") {
        document.activeElement?.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", keyCode: 27, bubbles: true }),
        );
      } else {
        dialog.querySelector<HTMLButtonElement>('button[aria-label="Close"]')!.click();
      }
      await settle(TestBed.getLastFixture());

      expect(document.querySelector("[role=dialog]")).toBeNull();
      expect(document.activeElement).toBe(trigger);
    },
  );
});
