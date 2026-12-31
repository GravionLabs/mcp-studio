import { describe, expect, it } from "vitest";
import { stale, unexpected } from "./baseline";
import type { Entry, Finding } from "./baseline";

const finding: Finding = {
  view: "trace",
  theme: "dark",
  check: "contrast",
  rule: "",
  selector: "app-root > button.run",
};
const entry: Entry = {
  check: "contrast",
  rule: "",
  selector: ".* > button\\.run",
  reason: "drawn by the library",
};

describe("the baseline of the browser check", () => {
  it("covers a finding in every view and theme it does not name", () => {
    expect(unexpected([finding], [entry])).toEqual([]);
    expect(stale([finding], [entry])).toEqual([]);
  });

  it.each([
    { check: "axe" },
    { rule: "label" },
    { view: "inspector" },
    { theme: "light" },
    { selector: "button\\.run" },
  ])("does not cover a finding that differs in $check$rule$view$theme$selector", (difference) => {
    const other = { ...entry, ...difference };

    expect(unexpected([finding], [other])).toEqual([finding]);
    expect(stale([finding], [other])).toEqual([other]);
  });

  it("reports an entry once nothing is found any more", () => {
    expect(stale([], [entry])).toEqual([entry]);
  });

  it("reports an entry without a reason, and lets it cover nothing", () => {
    const silent = { ...entry, reason: " " };

    expect(unexpected([finding], [silent])).toEqual([finding]);
    expect(stale([finding], [silent])).toEqual([silent]);
  });

  it("has nothing to report without findings and entries", () => {
    expect(unexpected([], [])).toEqual([]);
    expect(stale([], [])).toEqual([]);
  });
});
