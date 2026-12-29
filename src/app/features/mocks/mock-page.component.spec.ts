import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { choose, field, settle, textOf } from "../../../testing/screen";
import type { Mock, MockEntry } from "../../core/bindings";
import { ToastService } from "../../core/toast.service";
import { MockPage } from "./mock-page";

const shop: Mock = {
  id: "m1",
  name: "Shop",
  url: "http://127.0.0.1:38465/mock/Shop",
  createdAt: 1,
  responses: 3,
  handshakes: [],
  options: { unmatched: "error", latency: false },
};

async function open(canned: CannedAnswers, id = "m1") {
  const ipc = fakeIpc({ mockEntries: [], ...canned });
  TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
  const fixture = TestBed.createComponent(MockPage);
  fixture.componentRef.setInput("id", id);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  /** What the choice for unmatched requests shows. */
  const unmatched = () => textOf(page.querySelector(".hx-select-trigger") as HTMLElement);
  const chooseUnmatched = (option: string) =>
    choose(fixture, page, "Unmatched requests get", option);
  const latency = () => field(page, "Answers take as long as recorded");
  const change = async (control: HTMLElement) => {
    control.dispatchEvent(new Event("change"));
    await settle(fixture);
  };
  const saved = () => ipc.calls.filter((c) => c.command === "mockSetOptions").map((c) => c.args);
  return { page, unmatched, chooseUnmatched, latency, change, saved };
}

describe("the page of a mock", () => {
  it("shows the options of its mock", async () => {
    const other: Mock = {
      ...shop,
      id: "m2",
      name: "Other",
      options: { unmatched: "firstResponse", latency: true },
    };
    const { page, unmatched, latency } = await open({ mockList: [shop, other] }, "m2");

    expect(textOf(page.querySelector("h2") as HTMLElement)).toBe("Other");
    expect(unmatched()).toBe("the first response");
    expect(latency().checked).toBe(true);
  });

  it("lists the entries of its mock", async () => {
    const entry: MockEntry = { position: 0, method: "tools/call", name: "add", durationMs: 12 };
    const { page } = await open(
      {
        mockList: [shop, { ...shop, id: "m2", name: "Other" }],
        mockEntries: (id) => (id === "m2" ? [entry] : []),
      },
      "m2",
    );

    // The entries are read after the page shows its mock, which `settle` does not always wait for.
    const listed = await vi.waitFor(() => {
      const entries = Array.from(page.querySelectorAll(".entry")).map(textOf);
      expect(entries).toHaveLength(1);
      return entries;
    });
    expect(listed[0]).toContain("tools/call");
    expect(listed[0]).toContain("add");
  });

  it("stores each change together with the other option", async () => {
    const { chooseUnmatched, latency, change, saved } = await open({
      mockList: [shop],
      mockSetOptions: undefined,
    });

    await chooseUnmatched("the first response");
    latency().checked = true;
    await change(latency());

    expect(saved()).toEqual([
      ["m1", { unmatched: "firstResponse", latency: false }],
      ["m1", { unmatched: "firstResponse", latency: true }],
    ]);
  });

  it("puts an option back that could not be stored and says why", async () => {
    const { unmatched, chooseUnmatched, latency, change, saved } = await open({
      mockList: [shop],
      mockSetOptions: () => {
        throw new Error("mock m1 not found");
      },
    });

    await chooseUnmatched("the first response");
    latency().checked = true;
    await change(latency());

    expect(unmatched()).toBe("an error");
    expect(latency().checked).toBe(false);
    expect(saved()).toHaveLength(2);
    expect(TestBed.inject(ToastService).toasts()[0]?.detail).toContain("not found");
  });

  it("says when the mock is gone or cannot be loaded", async () => {
    const { page } = await open({ mockList: [shop] }, "gone");
    expect(textOf(page)).toContain("There is no such mock.");

    TestBed.resetTestingModule();
    const failed = await open({
      mockList: () => {
        throw new Error("database is gone");
      },
    });
    expect(failed.page.querySelector(".problem")?.textContent).toContain("database is gone");
  });
});
