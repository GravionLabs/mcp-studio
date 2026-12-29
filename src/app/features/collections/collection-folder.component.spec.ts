import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import type { CollectionTree, SavedRequest } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { fakeIpc } from "../../../testing/fake-ipc";
import { WEATHER } from "../../../testing/sample-data";
import { settle, textOf } from "../../../testing/screen";
import { CollectionFolder } from "./collection-folder";
import { CollectionsStore } from "./collections.store";

const REQUEST: SavedRequest = {
  id: "r1",
  collectionId: "outer",
  serverId: WEATHER,
  method: "tools/call",
  toolName: "forecast",
  name: "Forecast Zurich",
  arguments: {},
  notes: "",
  sortOrder: 0,
};
const TREE: CollectionTree = {
  collections: [
    { id: "outer", parentId: null, name: "Smoke", sortOrder: 0 },
    { id: "inner", parentId: "outer", name: "Nightly", sortOrder: 0 },
  ],
  requests: [REQUEST],
};

async function render(confirmed = false) {
  const ipc = fakeIpc({ collectionsTree: TREE, collectionDelete: undefined });
  const confirm = vi.fn(async () => confirmed);
  TestBed.configureTestingModule({
    providers: [
      provideRouter([]),
      ...ipc.providers,
      { provide: DialogService, useValue: { confirm } },
    ],
  });
  const store = TestBed.inject(CollectionsStore);
  await store.load();
  const fixture = TestBed.createComponent(CollectionFolder);
  fixture.componentRef.setInput("folder", store.roots()[0]);
  const page = fixture.nativeElement as HTMLElement;
  document.body.append(page);
  await settle(fixture);
  const named = (label: string) => page.querySelector<HTMLElement>(`[aria-label="${label}"]`);
  const row = (text: string) =>
    Array.from(page.querySelectorAll<HTMLButtonElement>("button[hx-list-row]")).find((element) =>
      textOf(element).includes(text),
    )!;
  const press = (key: string, keyCode: number) =>
    document.activeElement!.dispatchEvent(
      new KeyboardEvent("keydown", { key, keyCode, bubbles: true }),
    );
  return { fixture, ipc, confirm, named, row, press };
}

describe("CollectionFolder", () => {
  it("opens and closes on its row, with nested folders one level further in", async () => {
    const { fixture, row } = await render();
    const toggle = row("Smoke");
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    expect(row("Nightly")).toBeUndefined();

    // A native button: Enter and Space click it.
    toggle.click();
    await settle(fixture);

    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    expect(row("Nightly").closest(".children")).not.toBeNull();

    toggle.click();
    await settle(fixture);
    expect(row("Nightly")).toBeUndefined();
  });

  it("reaches the named actions of a folder and of a request with the arrow keys", async () => {
    const { fixture, row, named, press } = await render();
    row("Smoke").click();
    await settle(fixture);

    row("Smoke").focus();
    for (const label of [
      "New subfolder in Smoke",
      "Rename folder Smoke",
      "Export folder Smoke",
      "Delete folder Smoke",
    ]) {
      press("ArrowRight", 39);
      expect(document.activeElement).toBe(named(label));
    }

    row("Forecast Zurich").focus();
    press("ArrowRight", 39);
    expect(document.activeElement).toBe(named("Delete request Forecast Zurich"));
    press("ArrowLeft", 37);
    expect(document.activeElement).toBe(row("Forecast Zurich"));
  });

  it("asks before it deletes a folder, and keeps it when the answer is no", async () => {
    const { fixture, ipc, confirm, named } = await render(false);

    named("Delete folder Smoke")!.click();
    await settle(fixture);

    expect(confirm).toHaveBeenCalledWith('Delete "Smoke" and its 1 saved request?', {
      confirmLabel: "Delete",
      danger: true,
    });
    expect(ipc.calls.map((call) => call.command)).not.toContain("collectionDelete");
  });

  it("deletes the folder after a yes", async () => {
    const { fixture, ipc, named } = await render(true);

    named("Delete folder Smoke")!.click();
    await settle(fixture);

    expect(ipc.calls).toContainEqual({ command: "collectionDelete", args: ["outer"] });
  });
});
