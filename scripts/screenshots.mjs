// The pictures of the README and the site: `pnpm screenshots [name...] [--out <dir>]` writes
// `<name>-<theme>.png` for the light and the dark theme (default folder `site/public/screenshots`).
// The demo build of the app runs in headless Chromium with the demo backend instead of Tauri, a fixed
// clock, no animation and a fixed window, so two runs give the same images. A command the demo
// backend does not answer fails the run with its name; a failed view leaves a picture in `tmp/shots/`.
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { readFile } from "node:fs/promises";
import { createServer } from "node:http";
import { extname, join, resolve, sep } from "node:path";
import { chromium } from "playwright";
import { parseArgs } from "./screenshots/args.mjs";
import { TIME, VIEWPORT, VIEWS } from "./screenshots/views.mjs";

const root = resolve(import.meta.dirname, "..");
const BUILD = join(root, "tmp/screenshots-app");
const THEMES = ["light", "dark"];
const TYPES = {
  ".css": "text/css",
  ".html": "text/html",
  ".js": "text/javascript",
  ".json": "application/json",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".woff2": "font/woff2",
};

/** Builds the app in its `demo` configuration (angular.json) and returns the folder to serve. */
function build() {
  execFileSync(
    process.execPath,
    [
      join(root, "node_modules/@angular/cli/bin/ng.js"),
      "build",
      "--configuration",
      "demo",
      "--output-path",
      BUILD,
    ],
    { cwd: root, stdio: "inherit" },
  );
  return join(BUILD, "browser");
}

/** Serves the built files on a free port of the loopback interface. */
async function serve(folder) {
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

/** One view in one theme, in its own context, so no state is carried from picture to picture. */
async function shoot(browser, url, view, theme, out) {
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
  try {
    await page.clock.setFixedTime(new Date(TIME));
    // The start value of the theme (`initialColorMode`) and the widths of the columns.
    await page.addInitScript(
      ([mode, layout]) => {
        localStorage.setItem("mcp-studio.theme", mode);
        if (layout) localStorage.setItem("mcp-studio.layout", layout);
      },
      [theme, view.layout ? JSON.stringify(view.layout) : null],
    );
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
    const file = join(out, `${view.name}-${theme}.png`);
    await page.screenshot({ path: file, animations: "disabled", caret: "hide" });
    console.log(file);
  } catch (error) {
    // What the page showed when the view failed, for a look (git-ignored `tmp/`).
    mkdirSync(join(root, "tmp/shots"), { recursive: true });
    await page
      .screenshot({ path: join(root, `tmp/shots/failed-${view.name}-${theme}.png`) })
      .catch(() => {});
    throw error;
  } finally {
    await context.close();
  }
}

async function main() {
  const { out, names } = parseArgs(
    process.argv.slice(2),
    VIEWS.map((view) => view.name),
  );
  const folder = resolve(out);
  mkdirSync(folder, { recursive: true });
  const { server, url } = await serve(build());
  const failures = [];
  try {
    // Without these, anti-aliased pixels differ by a shade between runs: the raster work must not
    // depend on the GPU, on which tiles were painted before, or on the timing of the threads.
    const browser = await chromium.launch({
      args: [
        "--disable-gpu",
        "--disable-partial-raster",
        "--disable-skia-runtime-opts",
        "--disable-threaded-animation",
        "--force-color-profile=srgb",
        "--num-raster-threads=1",
      ],
    });
    try {
      for (const view of VIEWS.filter((v) => names.includes(v.name))) {
        for (const theme of THEMES) {
          await shoot(browser, url, view, theme, folder).catch((error) => {
            const reason = error.message.split("\n").slice(0, 3).join(" ");
            failures.push(`${view.name} (${theme}): ${reason}`);
          });
        }
      }
    } finally {
      await browser.close();
    }
  } finally {
    server.close();
  }
  if (failures.length) {
    console.error(`\n${failures.length} failed:\n- ${failures.join("\n- ")}`);
    process.exitCode = 1;
  }
}

main().catch((error) => {
  console.error(error.message);
  process.exitCode = 1;
});
