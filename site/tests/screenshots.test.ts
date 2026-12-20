// The link check of a build sees links, not pictures: a missing file would show as a broken image.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { DEFAULT_OUT } from "../../scripts/screenshots/args.mjs";
import { VIEWS } from "../../scripts/screenshots/views.mjs";
import { screenshotReferences } from "./screenshot-references";

const root = join(import.meta.dirname, "../..");
const sitePages = readdirSync(join(root, "site"), { recursive: true, encoding: "utf8" })
  .filter((f) => /\.(md|mdx|astro|html)$/.test(f))
  // The last `$`: the build folder `.astro` itself ends like a component.
  .filter((f) => !/(^|\/|\\)(node_modules|dist|\.astro)(\/|\\|$)/.test(f))
  .map((f) => join("site", f));
const pages = ["README.md", ...sitePages];
const read = (page: string) => readFileSync(join(root, page), "utf8");
const missing = (files: string[]) => files.filter((f) => !existsSync(join(root, DEFAULT_OUT, f)));

describe("screenshots", () => {
  it.each(pages)("%s names only pictures that `pnpm screenshots` wrote", (page) => {
    expect(missing(screenshotReferences(read(page)))).toEqual([]);
  });

  it("has a light and a dark picture of every view", () => {
    const files = VIEWS.flatMap(({ name }) => [`${name}-light.png`, `${name}-dark.png`]);
    expect(missing(files)).toEqual([]);
  });

  it("the README shows a screenshot before its first section", () => {
    const firstScreen = read("README.md").split(/^## /m)[0] ?? "";
    expect(screenshotReferences(firstScreen).length).toBeGreaterThan(0);
  });
});

describe("screenshotReferences", () => {
  it("finds the pictures of Markdown, HTML and component tags", () => {
    const page = [
      "![Trace](site/public/screenshots/trace-light.png)",
      '<source srcset="/mcp-studio/screenshots/trace-dark.png">',
      '<Screenshot src="server-list-dark.png" light="server-list-light.png" />',
    ].join("\n");
    expect(screenshotReferences(page)).toEqual([
      "trace-light.png",
      "trace-dark.png",
      "server-list-dark.png",
      "server-list-light.png",
    ]);
  });

  it("ignores other images and an empty page", () => {
    expect(screenshotReferences("![Logo](logo.png) <img src='dark.png'>")).toEqual([]);
    expect(screenshotReferences("")).toEqual([]);
  });
});
