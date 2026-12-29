import { Component } from "@angular/core";
import { TestBed } from "@angular/core/testing";
import { provideRouter, Router } from "@angular/router";
import { describe, expect, it } from "vitest";
import { settle, textOf } from "../../../testing/screen";
import { Tabs } from "./tabs";
import { WorkspaceTabsService } from "./workspace-tabs.service";

@Component({ template: "" })
class Page {}

async function render(...ids: string[]) {
  TestBed.configureTestingModule({ providers: [provideRouter([{ path: "**", component: Page }])] });
  const service = TestBed.inject(WorkspaceTabsService);
  for (const id of ids) service.open({ id, title: id.toUpperCase(), route: `/${id}` });
  const router = TestBed.inject(Router);
  await router.navigateByUrl("/");
  const fixture = TestBed.createComponent(Tabs);
  await settle(fixture);
  const root = fixture.nativeElement as HTMLElement;
  const all = () => Array.from(root.querySelectorAll<HTMLElement>('[role="tab"]'));
  const tab = (name: string) => all().find((element) => textOf(element) === name)!;
  const titles = () => all().map(textOf);
  const selected = () =>
    titles().filter((name) => tab(name).getAttribute("aria-selected") === "true");
  const click = async (element: HTMLElement) => {
    element.click();
    await settle(fixture);
  };
  const press = async (element: HTMLElement, key: string) => {
    element.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true }));
    await settle(fixture);
  };
  const closeButton = (name: string) =>
    root.querySelector<HTMLElement>(`button[aria-label="Close ${name}"]`)!;
  /** Opens the list of all tabs, which the bar offers when they do not fit. */
  const openList = async () => {
    const strip = root.querySelector<HTMLElement>(".hx-tab-scroller")!;
    Object.defineProperty(strip, "scrollWidth", { value: 900 });
    Object.defineProperty(strip, "clientWidth", { value: 300 });
    // A changed tab makes the strip measure itself again.
    service.open({ id: "d", title: "D", route: "/d" });
    await settle(fixture);
    await settle(fixture);
    await click(root.querySelector<HTMLElement>('button[aria-label="All tabs"]')!);
    return Array.from(document.querySelectorAll<HTMLElement>('[role^="menuitem"]'));
  };
  return { router, service, tab, titles, selected, click, press, closeButton, openList };
}

describe("Workspace tabs", () => {
  it("opens the page of a clicked tab", async () => {
    const { router, tab, selected, click } = await render("a", "b");

    await click(tab("A"));

    expect(router.url).toBe("/a");
    expect(selected()).toEqual(["A"]);
  });

  it.each(["Enter", " "])("opens the page of a tab with %j", async (key) => {
    const { router, tab, selected, press } = await render("a", "b");

    await press(tab("A"), key);

    expect(router.url).toBe("/a");
    expect(selected()).toEqual(["A"]);
  });

  it("returns to the page of the active tab from a page without one", async () => {
    const { router, tab, click, press } = await render("a", "b");

    await click(tab("B"));
    expect(router.url).toBe("/b");

    await router.navigateByUrl("/");
    await press(tab("B"), "Enter");
    expect(router.url).toBe("/b");
  });

  it("moves to another tab and opens it with the arrow keys", async () => {
    const { router, tab, selected, press } = await render("a", "b", "c");

    await press(tab("C"), "ArrowRight");
    expect(router.url).toBe("/a");
    await press(tab("A"), "ArrowLeft");
    expect(router.url).toBe("/c");
    expect(selected()).toEqual(["C"]);
  });

  it("closes another tab with its button and stays on the active one", async () => {
    const { router, titles, selected, click, closeButton } = await render("a", "b", "c");

    await click(closeButton("A"));

    expect(titles()).toEqual(["B", "C"]);
    expect(selected()).toEqual(["C"]);
    expect(router.url).toBe("/c");
  });

  it("opens the left neighbour when the active tab is closed", async () => {
    const { router, tab, titles, selected, click, closeButton } = await render("a", "b", "c");

    await click(tab("B"));
    await click(closeButton("B"));

    expect(titles()).toEqual(["A", "C"]);
    expect(selected()).toEqual(["A"]);
    expect(router.url).toBe("/a");
  });

  it("closes a tab with Delete, the last one leading to the start page", async () => {
    const { router, service, tab, titles, press } = await render("a", "b");

    await press(tab("B"), "Delete");
    expect(router.url).toBe("/a");

    await press(tab("A"), "Delete");
    expect(titles()).toEqual([]);
    expect(service.activeId()).toBeNull();
    expect(router.url).toBe("/");
  });

  it("lists all tabs in a menu when they do not fit, and opens the chosen one", async () => {
    const { router, openList, click } = await render("a", "b", "c");

    const entries = await openList();
    expect(entries.map(textOf)).toEqual(["A", "B", "C", "D"]);

    await click(entries[1]);
    expect(router.url).toBe("/b");
  });

  it("returns to the page of the active tab chosen in the list of all tabs", async () => {
    const { router, openList, click } = await render("a", "b", "c");

    // D was opened last, so it is the active one.
    await click((await openList())[3]);

    expect(router.url).toBe("/d");
  });
});
