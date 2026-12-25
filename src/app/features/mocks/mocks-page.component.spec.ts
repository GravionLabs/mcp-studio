import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import type { Mock } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { MocksPage } from "./mocks-page";

const shop: Mock = {
  id: "m1",
  name: "Shop",
  url: "http://127.0.0.1:38465/mock/Shop",
  createdAt: 1,
  responses: 3,
  handshakes: [{ method: "server/discover", protocolVersion: null, client: null }],
};

async function open(canned: CannedAnswers, confirm = true) {
  const ipc = fakeIpc(canned);
  TestBed.configureTestingModule({
    providers: [
      ...ipc.providers,
      { provide: DialogService, useValue: { confirm: () => Promise.resolve(confirm) } },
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
  return { page, press, called };
}

describe("the Mocks page", () => {
  it("lists a mock with its address and handshake", async () => {
    const { page } = await open({ mockList: [shop] });

    const row = textOf(page.querySelector(".mock") as HTMLElement);
    expect(row).toContain("Shop");
    expect(row).toContain(shop.url);
    expect(row).toContain("server/discover");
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

    await press("Remove");

    expect(called("mockRemove")[0]?.args).toEqual(["m1"]);
    expect(textOf(page)).toContain("There is no mock.");
  });

  it("keeps the mock when the removal is not confirmed", async () => {
    const { press, called } = await open({ mockList: [shop] }, false);

    await press("Remove");

    expect(called("mockRemove")).toEqual([]);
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
