import type { Page } from "@playwright/test";
import { VIEWS as PICTURED } from "../scripts/screenshots/views.mjs";

/** A view of the app; `layout` is what `mcp-studio.layout` holds when it starts. */
export interface View {
  name: string;
  layout?: object;
  run(page: Page, url: string): Promise<void>;
}

/** Opens a route of the app and waits for the sample servers in the sidebar. */
async function open(page: Page, url: string, route: string): Promise<void> {
  await page.goto(`${url}#${route}`);
  await page.locator("app-sidebar").getByRole("link", { name: "Weather" }).waitFor();
}

/**
 * The views of the pictures, and what they do not show: a form, an open dialog, an open menu and the
 * open list of a select. A view that exists only for the check gets no picture.
 */
export const VIEWS: View[] = [
  ...PICTURED,
  {
    name: "server-form",
    async run(page, url) {
      await open(page, url, "/servers/new");
      await page.locator("app-server-form input").first().waitFor();
    },
  },
  {
    name: "dialog",
    async run(page, url) {
      await open(page, url, "/servers/demo-weather");
      await page.getByRole("button", { name: "Export session…" }).click();
      await page.getByRole("dialog", { name: "Export session" }).waitFor();
    },
  },
  {
    name: "menu",
    // A narrow middle column, so the tabs overflow and the bar offers the menu of all of them.
    layout: { sidebar: 220, inspector: 700, inspectorOpen: true },
    async run(page, url) {
      await open(page, url, "/servers/demo-weather/tools/get_forecast");
      const tabs = page.locator("app-tabs").getByRole("tab");
      for (const route of [
        "settings",
        "providers",
        "environments",
        "prices",
        "clients",
        "traces",
      ]) {
        const before = await tabs.count();
        await page.goto(`${url}#/${route}`);
        await tabs.nth(before).waitFor();
      }
      await page.getByRole("button", { name: "All tabs" }).click();
      await page.getByRole("menu", { name: "All tabs" }).waitFor();
    },
  },
  {
    name: "select",
    async run(page, url) {
      await open(page, url, "/servers/demo-weather");
      await page.getByRole("combobox", { name: "Environment" }).click();
      await page.getByRole("listbox").waitFor();
    },
  },
];
