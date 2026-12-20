// The views of the screenshots: what the app does before each picture. `scripts/screenshots.mjs`
// runs them in light and dark against the demo backend (`src/demo/`). A step uses what a user sees
// (a button name, a text), so a renamed label fails the run instead of shooting the wrong screen.

/** The instant the clock is fixed to: `DEMO_NOW` of `src/demo/data.ts`. */
export const TIME = "2026-01-15T09:30:00Z";

/** The window of every picture. */
export const VIEWPORT = { width: 1440, height: 900 };

/** Opens a route of the app (hash routing) and waits for the sample servers in the sidebar. */
async function open(page, url, route) {
  await page.goto(`${url}#${route}`);
  await page.locator("app-sidebar").getByRole("link", { name: "Weather" }).waitFor();
}

export const VIEWS = [
  {
    name: "server-list",
    async run(page, url) {
      await open(page, url, "/servers/demo-weather");
      await page.getByText("get_forecast").first().waitFor();
    },
  },
  {
    name: "tool-call",
    async run(page, url) {
      await open(page, url, "/servers/demo-weather/tools/get_forecast");
      await page.getByRole("button", { name: "Run", exact: true }).click();
      await page.getByText("240 ms", { exact: true }).last().waitFor();
      await page.locator("app-result-view").waitFor();
    },
  },
  {
    name: "inspector",
    // A wide inspector: it is the subject of this picture.
    layout: { sidebar: 220, inspector: 700, inspectorOpen: true },
    async run(page, url) {
      await open(page, url, "/servers/demo-weather");
      const inspector = page.locator("app-inspector-panel");
      await inspector.locator(".msg").filter({ hasText: "get_forecast" }).first().click();
      await inspector
        .getByText(/This call|Session:/)
        .first()
        .waitFor();
    },
  },
  {
    name: "trace",
    layout: { sidebar: 220, inspector: 420, inspectorOpen: false },
    async run(page, url) {
      await open(page, url, "/traces");
      await page.getByRole("row", { name: /get_forecast/ }).click();
      await page.getByText("· attributes").waitFor();
    },
  },
];
