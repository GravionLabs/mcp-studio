import { describe, expect, it } from "vitest";
import { parseArgs } from "./args.mjs";

const views = ["server-list", "tool-call", "trace"];

describe("parseArgs", () => {
  it("shoots every view into the site folder by default", () => {
    expect(parseArgs([], views)).toEqual({ out: "site/public/screenshots", names: views });
  });

  it("takes view names and another folder", () => {
    expect(parseArgs(["--", "trace", "--out", "tmp/x", "server-list"], views)).toEqual({
      out: "tmp/x",
      names: ["server-list", "trace"],
    });
  });

  it.each([
    [["nope"], "unknown view: nope"],
    [["--theme"], "unknown option: --theme"],
    [["--out"], "--out needs a folder"],
    [["--out", "--theme"], "--out needs a folder"],
  ])("rejects %j", (args, message) => {
    expect(() => parseArgs(args, views)).toThrow(message);
  });
});
