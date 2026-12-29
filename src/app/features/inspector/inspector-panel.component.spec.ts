import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import type { MessageRecord } from "../../core/bindings";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, field, settle, textOf } from "../../../testing/screen";
import { VirtualList } from "../../ui/virtual-list/virtual-list";
import { InspectorPanel } from "./inspector-panel";
import { InspectorStore } from "./inspector.store";

describe("InspectorPanel", () => {
  const message = (id: number, changes: Partial<MessageRecord> = {}): MessageRecord => ({
    id,
    sessionId: "sess",
    serverId: "srv",
    direction: "out",
    jsonrpcId: String(id),
    method: "tools/call",
    payload: "{}",
    bytes: 2,
    isError: false,
    ts: 0,
    durationMs: null,
    tokens: null,
    tokenSource: null,
    spanId: null,
    mark: null,
    ...changes,
  });

  const render = async (answers: Parameters<typeof fakeIpc>[0]) => {
    const ipc = fakeIpc({
      messageOutputCheck: { status: "notChecked" },
      serverList: [],
      pricesList: [],
      sessionUsage: () => {
        throw new Error("not needed");
      },
      ...answers,
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    const fixture = TestBed.createComponent(InspectorPanel);
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;
    const rows = () => Array.from(page.querySelectorAll<HTMLButtonElement>(".msg"));
    const click = async (element: HTMLElement, init: MouseEventInit = {}) => {
      element.dispatchEvent(new MouseEvent("click", { bubbles: true, ...init }));
      await settle(fixture);
    };
    return { ipc, fixture, page, rows, click };
  };

  it("scrolls a message that was stepped to into view", async () => {
    const scroll = vi.spyOn(VirtualList.prototype, "scrollToIndex");
    const { fixture, rows } = await render({ messagesQuery: [message(1), message(2)] });
    const store = TestBed.inject(InspectorStore);

    store.step(-1);
    await settle(fixture);

    expect(scroll).toHaveBeenCalledExactlyOnceWith(1);
    expect(rows()).toHaveLength(2);
    expect(store.reveal()).toBeNull();
    scroll.mockRestore();
  });

  it("takes the focus into the search field when it is asked for", async () => {
    const { fixture, page } = await render({ messagesQuery: [] });
    document.body.append(page);
    const store = TestBed.inject(InspectorStore);

    store.wantSearchFocus();
    await settle(fixture);
    await settle(fixture);

    expect(document.activeElement).toBe(field(page, "Search payloads"));
    expect(store.searchFocusWanted()).toBe(false);
    page.remove();
  });

  it("offers the methods of both lifecycles in the method filter", async () => {
    const { fixture, page } = await render({ messagesQuery: [] });

    await choose(fixture, page, "Method", "server/discover");
    await choose(fixture, page, "Method", "initialize");

    expect(textOf(page.querySelector('[aria-label="Method"]')!)).toBe("initialize");
  });

  it("filters by method, direction, errors and search together", async () => {
    const { ipc, fixture, page, click } = await render({ messagesQuery: [] });
    const search = field(page, "Search payloads");

    await choose(fixture, page, "Method", "tools/call");
    await choose(fixture, page, "Direction", "Received");
    await click(page.querySelector<HTMLInputElement>(".filters input[type=checkbox]")!);
    search.value = "city";
    search.dispatchEvent(new Event("change"));
    await settle(fixture);

    const last = () => ipc.calls.findLast((c) => c.command === "messagesQuery")?.args;
    expect(last()).toMatchObject([
      { method: "tools/call", direction: "in", errorsOnly: true, search: "city" },
    ]);

    await choose(fixture, page, "Method", "Any method");

    expect(last()).toMatchObject([{ method: null, direction: "in" }]);
  });

  // Enter and Space on a native button arrive as its click event, which happy-dom does not derive.
  it("draws a row as a native button that says whether it is chosen", async () => {
    const { rows, page, click } = await render({ messagesQuery: [message(1), message(2)] });
    const [first, second] = rows();

    expect(first?.tagName).toBe("BUTTON");
    expect(first?.getAttribute("type")).toBe("button");
    expect(first?.getAttribute("aria-pressed")).toBe("false");

    await click(first!);
    expect(first?.getAttribute("aria-pressed")).toBe("true");
    expect(page.querySelector(".detail-head")?.textContent).toContain("#1");

    await click(second!);
    expect(first?.getAttribute("aria-pressed")).toBe("false");
    expect(second?.getAttribute("aria-pressed")).toBe("true");
  });

  it("compares two chosen messages and counts the tokens of one exactly", async () => {
    const { ipc, rows, page, click } = await render({
      messagesQuery: [
        message(1, { tokens: 5, tokenSource: "estimate" }),
        message(2, { payload: '{"a":1}' }),
      ],
      messageCountExact: 7,
    });

    await click(rows()[0]!);
    await click(button(page, "Count exactly"));
    expect(ipc.calls.find((c) => c.command === "messageCountExact")).toBeDefined();
    expect(page.querySelector(".detail-head")?.textContent).toContain("7 tokens");

    await click(rows()[1]!, { ctrlKey: true });
    await click(button(page, "Compare 2 messages"));
    expect(page.querySelector("app-json-diff")).not.toBeNull();

    await click(button(page, "Close"));
    expect(page.querySelector("app-json-diff")).toBeNull();
  });

  it("marks a violating response in its row and lists the violations in the detail", async () => {
    const row = (id: number, direction: "out" | "in", method: string | null) => ({
      id,
      sessionId: "sess",
      serverId: "srv",
      direction,
      jsonrpcId: "1",
      method,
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
    const ipc = fakeIpc({
      messagesQuery: [row(1, "out", "tools/call"), row(2, "in", null)],
      messageOutputCheck: {
        status: "violations",
        violations: [{ pointer: "/total", message: "not an integer" }],
      },
      serverList: [],
      pricesList: [],
      sessionUsage: () => {
        throw new Error("not needed");
      },
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });

    const fixture = TestBed.createComponent(InspectorPanel);
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;
    const rows = page.querySelectorAll<HTMLElement>(".msg");
    // The check starts only after the list has reported its rows, which can take more than one settle.
    await vi.waitFor(() =>
      expect(rows[1]?.querySelector(".mark")?.textContent?.trim()).toBe("invalid output"),
    );
    expect(rows[0]?.querySelector(".mark")).toBeNull();
    expect(ipc.calls.filter((c) => c.command === "messageOutputCheck")).toHaveLength(1);

    rows[1]?.click();
    await settle(fixture);
    expect(page.querySelector('ul[aria-label="Output schema violations"]')?.textContent).toContain(
      "not an integer",
    );
  });

  it("checks only the rows that are shown of a long session", async () => {
    const messages = Array.from({ length: 10_000 }, (_, i) => ({
      id: i + 1,
      sessionId: "sess",
      serverId: "srv",
      direction: "in" as const,
      jsonrpcId: String(i),
      method: null,
      payload: "{}",
      bytes: 2,
      isError: false,
      ts: 0,
      durationMs: null,
      tokens: null,
      tokenSource: null,
      spanId: null,
      mark: null,
    }));
    const ipc = fakeIpc({
      messagesQuery: messages,
      messageOutputCheck: { status: "notChecked" },
      serverList: [],
      pricesList: [],
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });

    const fixture = TestBed.createComponent(InspectorPanel);
    await settle(fixture);
    const checked = ipc.calls.filter((c) => c.command === "messageOutputCheck");

    expect(checked.length).toBeGreaterThan(0);
    expect(checked.length).toBeLessThan(100);
  });
});
