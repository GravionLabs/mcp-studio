import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { settle, textOf } from "../../../testing/screen";
import type { Span } from "../../core/bindings";
import { TracesPage } from "./traces-page";

const span = (id: string, patch: Partial<Span>): Span => ({
  id,
  traceId: "t1",
  parentId: null,
  kind: "session",
  name: id,
  serverId: null,
  startedAt: 1000,
  endedAt: 3000,
  status: "ok",
  tokens: null,
  attributes: {},
  ...patch,
});

const root = span("root", { name: "Claude Code" });
const failed = span("call", {
  parentId: "root",
  kind: "tool",
  name: "list_issues",
  status: "error",
  attributes: { reason: "denied" },
});
const stopped = span("stopped", {
  parentId: "root",
  kind: "llm",
  name: "plan",
  startedAt: 2000,
  status: "cancelled",
});
const older = span("older", { traceId: "t0", name: "Cursor" });

async function render() {
  const ipc = fakeIpc({
    spansQuery: (filter) => {
      if (filter.rootsOnly) return [older, root];
      return filter.traceId === "t1" ? [root, failed, stopped] : [older];
    },
    traceExportConfig: {},
    traceExportStatus: { lastAttemptAt: null, lastSuccessAt: null, lastError: null, exported: 0 },
  });
  TestBed.configureTestingModule({ providers: ipc.providers });
  const fixture = TestBed.createComponent(TracesPage);
  await settle(fixture);
  return { fixture, page: fixture.nativeElement as HTMLElement };
}

const rows = (page: HTMLElement) =>
  Array.from(page.querySelectorAll("tbody tr"), (row) =>
    Array.from(row.querySelectorAll("td"), textOf),
  );

describe("the Traces page", () => {
  it("lists the newest session first, chosen, and names the other one too", async () => {
    const { fixture, page } = await render();
    const sessions = Array.from(page.querySelectorAll<HTMLButtonElement>("hx-list button"));

    expect(sessions.map((row) => row.querySelector("span span")?.textContent)).toEqual([
      "Claude Code",
      "Cursor",
    ]);
    expect(sessions.map((row) => row.getAttribute("aria-pressed"))).toEqual(["true", "false"]);

    sessions[1].click();
    await settle(fixture);

    expect(rows(page)).toHaveLength(1);
    expect(sessions[1].getAttribute("aria-pressed")).toBe("true");
  });

  it("shows the spans as a table that names kind and failure in words", async () => {
    const { page } = await render();

    expect(rows(page).map((cells) => cells[0])).toEqual([
      "session Claude Code",
      "tool list_issues error",
      "llm plan cancelled",
    ]);
    expect(rows(page)[0].slice(2)).toEqual(["2.00 s", "–"]);
    expect(page.querySelectorAll("table[hx-table] tbody td button[hx-button]")).toHaveLength(3);
  });

  it.each([
    ["its button", "button"],
    ["another cell of its row", "td:last-child"],
  ])("chooses a span by %s", async (_, target) => {
    const { fixture, page } = await render();

    page.querySelectorAll("tbody tr")[1].querySelector<HTMLElement>(target)!.click();
    await settle(fixture);

    const pressed = Array.from(page.querySelectorAll("tbody button"), (b) =>
      b.getAttribute("aria-pressed"),
    );
    expect(pressed).toEqual(["false", "true", "false"]);
    expect(textOf(page.querySelector(".detail strong")!)).toBe("list_issues");
  });
});
