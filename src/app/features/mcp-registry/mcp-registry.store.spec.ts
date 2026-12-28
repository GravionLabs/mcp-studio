import { Injector, runInInjectionContext } from "@angular/core";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { McpRegistryPage } from "../../core/bindings";
import { IpcError } from "../../core/ipc-error";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { McpRegistryStore, SEARCH_PAUSE_MS } from "./mcp-registry.store";

const page = (names: string[], nextCursor: string | null = null): McpRegistryPage => ({
  nextCursor,
  servers: names.map((name) => ({
    name,
    title: null,
    description: "",
    version: "1.0.0",
    packages: [],
    remotes: [],
    repositoryUrl: null,
    deprecated: false,
    statusMessage: null,
  })),
});

function create() {
  const calls: {
    search: string | null;
    cursor: string | null;
    answer: (page: McpRegistryPage) => Promise<void>;
    fail: (detail: string) => Promise<void>;
  }[] = [];
  const flush = () => vi.advanceTimersByTimeAsync(0).then(() => undefined);
  const ipc = {
    mcpRegistryList: (search: string | null, cursor: string | null) =>
      new Promise<McpRegistryPage>((resolve, reject) => {
        calls.push({
          search,
          cursor,
          answer: (value) => (resolve(value), flush()),
          fail: (detail) => (reject(new IpcError("mcp_registry_list", detail)), flush()),
        });
      }),
  };
  const injector = Injector.create({ providers: [{ provide: TauriIpcService, useValue: ipc }] });
  const store = runInInjectionContext(injector, () => new McpRegistryStore());
  const names = () => store.servers().map((server) => server.name);
  return { store, calls, names, destroy: () => injector.destroy() };
}

const pause = () => vi.advanceTimersByTimeAsync(SEARCH_PAUSE_MS);

describe("McpRegistryStore", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());

  it("asks nothing before the page opens it", () => {
    expect(create().calls).toHaveLength(0);
  });

  it("loads further pages with the last cursor and the same search, until there is none", async () => {
    const { store, calls, names } = create();
    store.setQuery("git");
    await pause();
    await calls[0].answer(page(["a"], "c1"));

    void store.loadMore();
    void store.loadMore();
    expect(calls).toHaveLength(2);
    await calls[1].answer(page(["a", "b"], "c2"));
    void store.loadMore();
    await calls[2].answer(page(["c"]));
    await store.loadMore();

    expect(calls.map((c) => [c.search, c.cursor])).toEqual([
      ["git", null],
      ["git", "c1"],
      ["git", "c2"],
    ]);
    expect(names()).toEqual(["a", "b", "c"]);
    expect(store.nextCursor()).toBeNull();
  });

  it("searches only after a pause in typing", async () => {
    const { store, calls } = create();
    store.setQuery("wea");
    await vi.advanceTimersByTimeAsync(SEARCH_PAUSE_MS - 1);
    store.setQuery(" weather ");
    await vi.advanceTimersByTimeAsync(SEARCH_PAUSE_MS - 1);
    expect(calls).toHaveLength(0);

    await vi.advanceTimersByTimeAsync(1);

    expect(calls.map((c) => c.search)).toEqual(["weather"]);
  });

  it("drops an answer that arrives after a newer search", async () => {
    const { store, calls, names } = create();
    store.setQuery("old");
    await pause();
    store.setQuery("new");
    await pause();

    await calls[1].answer(page(["new"]));
    await calls[0].answer(page(["old"], "c"));

    expect(names()).toEqual(["new"]);
    expect(store.nextCursor()).toBeNull();
  });

  it("drops a late failure too, and keeps loading for the newer search", async () => {
    const { store, calls } = create();
    void store.open();
    store.setQuery("new");
    await pause();

    await calls[0].fail("no connection");

    expect(store.error()).toBeNull();
    expect(store.loading()).toBe(true);
  });

  it("sends nothing with one or two characters and drops what is on its way", async () => {
    const { store, calls, names } = create();
    void store.open();
    for (const text of ["a", "ab"]) {
      store.setQuery(text);
      await pause();
      expect(store.tooShort()).toBe(true);
    }
    await calls[0].answer(page(["x"]));

    expect(calls).toHaveLength(1);
    expect(names()).toEqual([]);
    expect(store.loading()).toBe(false);

    store.setQuery("");
    await pause();
    expect(store.tooShort()).toBe(false);
    expect(calls.map((c) => c.search)).toEqual([null, null]);
  });

  it("does not ask again when the text is back before the pause ends", async () => {
    const { store, calls } = create();
    void store.open();
    await calls[0].answer(page(["a"]));
    store.setQuery("abc");
    store.setQuery("");
    await pause();

    expect(calls).toHaveLength(1);
  });

  it("repeats the failed first page", async () => {
    const { store, calls, names } = create();
    void store.open();
    await calls[0].fail("it answered HTTP 500");
    expect(store.error()).toBe("it answered HTTP 500");
    expect(store.loading()).toBe(false);

    void store.retry();
    expect(store.error()).toBeNull();
    await calls[1].answer(page(["a"]));

    expect(names()).toEqual(["a"]);
    expect(calls[1].cursor).toBeNull();
  });

  it("keeps the list when a further page fails, and repeats that page", async () => {
    const { store, calls, names } = create();
    void store.open();
    await calls[0].answer(page(["a"], "c1"));
    void store.loadMore();
    await calls[1].fail("no connection");
    expect(names()).toEqual(["a"]);

    void store.retry();
    await calls[2].answer(page(["b"]));

    expect(calls[2].cursor).toBe("c1");
    expect(names()).toEqual(["a", "b"]);
  });

  it("drops the results and the cursor when the registry changes, and repeats the search", async () => {
    const { store, calls, names } = create();
    store.useRegistry("https://old.example");
    store.setQuery("git");
    await pause();
    await calls[0].answer(page(["a"], "c1"));

    store.useRegistry("https://old.example");
    expect(calls).toHaveLength(1);
    store.useRegistry("https://new.example");

    expect(store.registry()).toBe("https://new.example");
    expect(names()).toEqual([]);
    expect(store.nextCursor()).toBeNull();
    expect([calls[1].search, calls[1].cursor]).toEqual(["git", null]);
  });

  it("drops an answer of the old registry that arrives after the change", async () => {
    const { store, calls, names } = create();
    store.useRegistry("https://old.example");
    void store.open();
    store.useRegistry("https://new.example");

    await calls[1].answer(page(["new"]));
    await calls[0].answer(page(["old"], "c"));

    expect(names()).toEqual(["new"]);
    expect(store.nextCursor()).toBeNull();
  });

  it("keeps the first list when the registry is named after the request", async () => {
    const { store, calls, names } = create();
    void store.open();
    await calls[0].answer(page(["a"]));

    store.useRegistry("https://old.example");

    expect(calls).toHaveLength(1);
    expect(names()).toEqual(["a"]);
  });

  it("sends no pending search after the page was left", async () => {
    const { store, calls, destroy } = create();
    store.setQuery("weather");
    destroy();
    await pause();

    expect(calls).toHaveLength(0);
  });
});
