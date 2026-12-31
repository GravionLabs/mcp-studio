// The start of the app for a headless browser: the demo build, a server for it and a page with the
// demo backend, a fixed clock and a fixed theme. Shared by `scripts/screenshots.mjs` and the browser
// test in `e2e/`.
import { execFileSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join, resolve, sep } from "node:path";
import { TIME, VIEWPORT } from "./views.mjs";

const root = resolve(import.meta.dirname, "../..");
const TYPES = {
  ".css": "text/css",
  ".html": "text/html",
  ".js": "text/javascript",
  ".json": "application/json",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".woff2": "font/woff2",
};

export const THEMES = ["light", "dark"];

/**
 * Builds the app in its `demo` configuration (angular.json) into `output` and returns the folder to
 * serve.
 */
export function build(output) {
  execFileSync(
    process.execPath,
    [
      join(root, "node_modules/@angular/cli/bin/ng.js"),
      "build",
      "--configuration",
      "demo",
      "--output-path",
      output,
    ],
    { cwd: root, stdio: "inherit" },
  );
  return join(output, "browser");
}

/** Serves the built files on a free port of the loopback interface. */
export async function serve(folder) {
  const server = createServer(async (request, response) => {
    const path = new URL(request.url ?? "/", "http://localhost").pathname;
    const file = join(folder, path === "/" ? "index.html" : path);
    try {
      if (!file.startsWith(folder + sep)) throw new Error("outside of the build");
      const body = await readFile(file);
      response.writeHead(200, {
        "content-type": TYPES[extname(file)] ?? "application/octet-stream",
      });
      response.end(body);
    } catch {
      response.writeHead(404);
      response.end();
    }
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return { server, url: `http://127.0.0.1:${server.address().port}/` };
}

/**
 * A page for one view in one theme, in its own context, so no state is carried from view to view.
 * `errors` collects what the page throws. The caller closes `context`.
 */
export async function openPage(browser, view, theme) {
  const context = await browser.newContext({
    viewport: VIEWPORT,
    deviceScaleFactor: 1,
    colorScheme: theme,
    reducedMotion: "reduce",
    locale: "en-US",
    timezoneId: "UTC",
  });
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  const errors = [];
  page.on("pageerror", (error) => errors.push(error.message));
  await page.clock.setFixedTime(new Date(TIME));
  // The start value of the theme (`initialColorMode`) and the widths of the columns.
  await page.addInitScript(
    ([mode, layout]) => {
      localStorage.setItem("mcp-studio.theme", mode);
      if (layout) localStorage.setItem("mcp-studio.layout", layout);
    },
    [theme, view.layout ? JSON.stringify(view.layout) : null],
  );
  return { context, page, errors };
}

/**
 * Brings `page` to `view` and waits until it is settled. Throws when the page failed or asked the
 * demo backend for a command it does not answer.
 */
export async function showView(page, errors, url, view) {
  await view.run(page, url);
  await page.mouse.move(0, 0);
  await page.evaluate(() => document.fonts.ready);
  // Let the signals settle: the panels that load after the view.
  await page.waitForTimeout(500);
  const missing = await page.evaluate(() => window.__demoFailures ?? []);
  if (missing.length) {
    throw new Error(`no demo answer for ${[...new Set(missing)].join(", ")}`);
  }
  if (errors.length) throw new Error(`the page failed: ${errors.join("; ")}`);
}
