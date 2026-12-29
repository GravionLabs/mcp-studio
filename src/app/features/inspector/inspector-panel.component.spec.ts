import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { settle } from "../../../testing/screen";
import { InspectorPanel } from "./inspector-panel";

describe("InspectorPanel", () => {
  it("offers the methods of both lifecycles in the method filter", async () => {
    const ipc = fakeIpc({ messagesQuery: [], serverList: [], pricesList: [] });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });

    const fixture = TestBed.createComponent(InspectorPanel);
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;
    const options = Array.from(
      page.querySelectorAll<HTMLOptionElement>("select[aria-label=Method] option"),
      (option) => option.value,
    );

    expect(options).toEqual(expect.arrayContaining(["server/discover", "initialize"]));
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
