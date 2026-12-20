import { mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { copySocialImage, socialImageHead } from "../social-preview";

const URL = "https://example.org/mcp-studio/social-preview.png";
let folder: string;

beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), "social-"));
});
afterEach(() => rmSync(folder, { recursive: true, force: true }));

describe("social preview", () => {
  it("names the image in og:image and twitter:image", () => {
    const source = join(folder, "source.png");
    writeFileSync(source, "png");
    expect(socialImageHead(source, URL)).toEqual([
      { tag: "meta", attrs: { property: "og:image", content: URL } },
      { tag: "meta", attrs: { name: "twitter:image", content: URL } },
    ]);
  });

  it("copies the image into the site", () => {
    const source = join(folder, "source.png");
    writeFileSync(source, "png");
    copySocialImage(source, folder);
    expect(readFileSync(join(folder, "social-preview.png"), "utf8")).toBe("png");
  });

  it("adds no tag and no file without an image", () => {
    const source = join(folder, "missing.png");
    expect(socialImageHead(source, URL)).toEqual([]);
    copySocialImage(source, folder);
    expect(readdirSync(folder)).toEqual([]);
  });
});
