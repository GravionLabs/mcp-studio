// The pictures of the README and the site: `pnpm screenshots [name...] [--out <dir>]` writes
// `<name>-<theme>.png` for the light and the dark theme (default folder `site/public/screenshots`).
// The demo build of the app runs in headless Chromium with the demo backend instead of Tauri, a fixed
// clock, no animation and a fixed window, so two runs give the same images. A command the demo
// backend does not answer fails the run with its name; a failed view leaves a picture in `tmp/shots/`.
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { chromium } from "playwright";
import { build, openPage, serve, showView, THEMES } from "./screenshots/app.mjs";
import { parseArgs } from "./screenshots/args.mjs";
import { VIEWS } from "./screenshots/views.mjs";

const root = resolve(import.meta.dirname, "..");
const BUILD = join(root, "tmp/screenshots-app");

/** One view in one theme, written as a picture to `out`. */
async function shoot(browser, url, view, theme, out) {
  const { context, page, errors } = await openPage(browser, view, theme);
  try {
    await showView(page, errors, url, view);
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
  const { server, url } = await serve(build(BUILD));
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
