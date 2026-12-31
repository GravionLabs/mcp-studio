import { Injector, runInInjectionContext } from "@angular/core";
import { describe, expect, it, vi } from "vitest";
import type { MessageFilter, MessageRecord, SessionSummary } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { NO_FILTER } from "./inspector.model";
import { InspectorStore, MAX_MESSAGES } from "./inspector.store";

let nextId = 1;
const message = (overrides: Partial<MessageRecord> = {}): MessageRecord => ({
  id: nextId++,
  sessionId: "sess",
  serverId: "srv",
  direction: "out",
  jsonrpcId: "1",
  method: "tools/list",
  payload: "{}",
  bytes: 2,
  isError: false,
  ts: 1000,
  durationMs: null,
  tokens: null,
  tokenSource: null,
  spanId: null,
  mark: null,
  ...overrides,
});

const session = (id: string, origin: string): SessionSummary => ({
  id,
  origin,
  startedAt: 0,
  endedAt: 0,
  messages: 1,
  serverName: "Weather",
  fileName: origin === "imported" ? "given.json" : null,
});

function create(rows: MessageRecord[] = [], failures = 0) {
  /** Sessions of mocks that were started later. */
  const ofMock: SessionSummary[] = [];
  let listings = 0;
  const removed: string[] = [];
  const queries: MessageFilter[] = [];
  const checks: number[] = [];
  let handler: ((m: MessageRecord) => void) | undefined;
  const ipc = {
    sessionList: async () => {
      listings++;
      return [session("rec", "studio"), session("old", "imported"), ...ofMock];
    },
    sessionImport: async (path: string) => {
      if (path === "broken") throw new Error("not imported");
      return session("new", "imported");
    },
    sessionRemove: async (id: string) => void removed.push(id),
    messagesQuery: async (filter: MessageFilter) => {
      queries.push(filter);
      return rows;
    },
    messageOutputCheck: async (id: number) => {
      checks.push(id);
      if (checks.length <= failures) throw new Error("busy");
      return { status: "valid" as const };
    },
    listen: async (_: string, h: (m: MessageRecord) => void) => {
      handler = h;
      return () => {};
    },
  };
  const injector = Injector.create({ providers: [{ provide: TauriIpcService, useValue: ipc }] });
  return {
    store: runInInjectionContext(injector, () => new InspectorStore()),
    queries,
    checks,
    removed,
    ofMock,
    listings: () => listings,
    emit: (m: MessageRecord) => handler?.(m),
  };
}

describe("InspectorStore", () => {
  it("loads with the filter translated for the backend", async () => {
    const { store, queries } = create();
    await store.setFilter({ serverId: "srv", errorsOnly: true, search: "boom" });
    expect(queries.at(-1)).toMatchObject({
      serverId: "srv",
      errorsOnly: true,
      search: "boom",
      method: null,
      direction: null,
      limit: 1000,
    });
  });

  it("appends live messages that match the filter, once", async () => {
    const { store, emit } = create();
    await store.startLive();
    await store.setFilter({ serverId: "srv" });
    const mine = message();
    emit(mine);
    emit(mine);
    emit(message({ serverId: "other" }));
    expect(store.messages().map((m) => m.id)).toEqual([mine.id]);
  });

  it("derives durations and request methods for live responses", async () => {
    const { store, emit } = create();
    await store.startLive();
    const request = message({ jsonrpcId: "7", method: "tools/call", ts: 1000 });
    emit(request);
    const response = message({ jsonrpcId: "7", method: null, direction: "in", ts: 1042 });
    emit(response);
    const stored = store.messages().find((m) => m.id === response.id);
    expect(stored?.durationMs).toBe(42);
    expect(store.requestMethod(response)).toBe("tools/call");
  });

  it("lets a method filter through responses of matching requests", async () => {
    const { store, emit } = create();
    await store.startLive();
    await store.setFilter({ method: "tools/call" });
    emit(message({ jsonrpcId: "1", method: "tools/list" }));
    emit(message({ jsonrpcId: "2", method: "tools/call" }));
    emit(message({ jsonrpcId: "2", method: null, direction: "in" }));
    emit(message({ jsonrpcId: "1", method: null, direction: "in" }));
    expect(store.messages()).toHaveLength(2);
  });

  it("keeps only the newest messages in memory", async () => {
    const { store } = create();
    for (let i = 0; i < MAX_MESSAGES + 10; i++) store.receive(message());
    expect(store.messages()).toHaveLength(MAX_MESSAGES);
  });

  it("tracks a selection of at most two messages for comparison", async () => {
    const a = message();
    const b = message();
    const c = message();
    const { store } = create([a, b, c]);
    await store.load();
    store.select(a.id, false);
    expect(store.selected()?.id).toBe(a.id);
    expect(store.comparison()).toBeNull();
    store.select(b.id, true);
    expect(store.comparison()?.map((m) => m.id)).toEqual([a.id, b.id]);
    store.select(c.id, true);
    expect(store.selectedIds()).toEqual([b.id, c.id]);
    store.select(a.id, false);
    expect(store.selectedIds()).toEqual([a.id]);
  });

  it("clears the view without touching later arrivals", async () => {
    const { store, emit } = create([message()]);
    await store.startLive();
    await store.load();
    store.clearView();
    expect(store.messages()).toEqual([]);
    emit(message());
    expect(store.messages()).toHaveLength(1);
  });

  it("replaces the estimate of a message with an exact count", async () => {
    const { store } = create([
      message({ id: 1, tokens: 7, tokenSource: "estimate" }),
      message({ id: 2 }),
    ]);
    await store.load();
    store.applyExactCount(1, 12);
    const [first, second] = store.messages();
    expect(first).toMatchObject({ tokens: 12, tokenSource: "exact" });
    expect(second?.tokenSource).toBeNull();
  });

  it("checks a shown response once, and again only after a failure", async () => {
    const response = message({ method: null, direction: "in" });
    const { store, checks } = create([], 1);
    await store.checkOutput(response);
    expect(store.outputChecks().size).toBe(0);
    await Promise.all([store.checkOutput(response), store.checkOutput(response)]);
    await store.checkOutput(response);
    await store.checkOutput(message());
    expect(checks).toEqual([response.id, response.id]);
    expect(store.outputChecks().get(response.id)).toEqual({ status: "valid" });
  });
});

describe("InspectorStore with imported sessions", () => {
  it("knows the imported sessions, not the recorded ones", async () => {
    const { store } = create();

    await store.loadServerless();

    expect([...store.serverless().keys()]).toEqual(["old"]);
  });

  it("looks up a session of a mock once, when its first live message arrives", async () => {
    const { store, ofMock, listings } = create();
    await store.loadServerless();
    ofMock.push(session("fresh", "mock"));

    store.receive(message({ id: 1, sessionId: "fresh", serverId: "" }));
    store.receive(message({ id: 2, sessionId: "fresh", serverId: "" }));
    store.receive(message({ id: 3, sessionId: "rec", serverId: "srv" }));

    await vi.waitFor(() => expect(store.serverless().get("fresh")?.origin).toBe("mock"));
    expect([...store.serverless().keys()]).toEqual(["old", "fresh"]);
    expect(listings()).toBe(2);
  });

  it("shows the session of an imported file alone, also for live messages", async () => {
    const { store, queries } = create();
    await store.setFilter({ serverId: "srv", errorsOnly: true });

    await store.importSession("given.json");
    store.receive(message({ sessionId: "sess" }));

    expect(store.serverless().get("new")?.fileName).toBe("given.json");
    expect(store.filter()).toEqual({ ...NO_FILTER, sessionId: "new" });
    expect(queries.at(-1)).toMatchObject({ sessionId: "new", serverId: null, errorsOnly: false });
    expect(store.messages()).toEqual([]);
  });

  it("changes nothing when the file is refused", async () => {
    const { store, queries } = create();

    await expect(store.importSession("broken")).rejects.toThrow("not imported");

    expect(store.filter()).toEqual(NO_FILTER);
    expect(queries).toEqual([]);
  });

  it("goes back to all messages when the shown session is removed", async () => {
    const { store, removed, queries } = create();
    await store.loadServerless();
    await store.openSession("old");

    await store.removeSession("old");

    expect(removed).toEqual(["old"]);
    expect(store.serverless().size).toBe(0);
    expect(store.filter().sessionId).toBe("");
    expect(queries.at(-1)?.sessionId).toBeNull();
  });

  it("leaves the session when a server is chosen", async () => {
    const { store } = create();
    await store.openSession("old");

    await store.setFilter({ serverId: "srv" });

    expect(store.filter().sessionId).toBe("");
  });
});

describe("InspectorStore keyboard", () => {
  it("steps through the loaded list and asks to show the message", async () => {
    const rows = [message(), message(), message()];
    const { store } = create(rows);
    await store.load();

    store.step(-1);
    expect(store.selectedIds()).toEqual([rows[2]!.id]);
    expect(store.reveal()).toBe(rows[2]!.id);

    store.revealed();
    store.step(1);
    expect(store.selectedIds()).toEqual([rows[2]!.id]);
    expect(store.reveal()).toBeNull();
  });

  it("goes on from the last clicked of two and drops the comparison", async () => {
    const rows = [message(), message(), message()];
    const { store } = create(rows);
    await store.load();
    store.select(rows[2]!.id, false);
    store.select(rows[0]!.id, true);

    store.step(1);

    expect(store.selectedIds()).toEqual([rows[1]!.id]);
  });

  it("keeps the wish for the focus until it is met", () => {
    const { store } = create();

    store.wantSearchFocus();
    expect(store.searchFocusWanted()).toBe(true);
    store.searchFocused();
    expect(store.searchFocusWanted()).toBe(false);
  });
});
