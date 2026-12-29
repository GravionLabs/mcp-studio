import { describe, expect, it } from "vitest";
import { compare, componentOf, countFindings, lower } from "./helix-ratchet.model.mjs";

const editor = "features/flows/flow-editor";
const counts = (n: number) => ({
  [editor]: { "flow-editor.html": { "helix/no-raw-control": n } },
});
const components = new Set([editor]);
const where = `${editor}: helix/no-raw-control in flow-editor.html`;

describe("componentOf", () => {
  it.each([
    ["src/app/features/flows/flow-editor.html", editor],
    ["src/app/features/flows/flow-editor.css", editor],
    ["src/app/app.css", "app"],
    ["src/styles.css", "styles"],
  ])("maps %s to %s", (path, component) => {
    expect(componentOf(path)).toBe(component);
  });
});

describe("countFindings", () => {
  it("counts per component, file and rule", () => {
    const html = { path: "src/app/app.html", rule: "helix/no-raw-control" };
    const css = { path: "src/app/app.css", rule: "color-no-hex" };
    expect(countFindings([html, css, html])).toEqual({
      app: {
        "app.html": { "helix/no-raw-control": 2 },
        "app.css": { "color-no-hex": 1 },
      },
    });
  });

  it("has no entry without findings", () => {
    expect(countFindings([])).toEqual({});
  });
});

describe("compare", () => {
  it("accepts equal counts", () => {
    expect(compare(counts(3), counts(3), components)).toEqual([]);
  });

  it("reports a higher count", () => {
    expect(compare(counts(3), counts(4), components)).toEqual([
      `${where}: 4 found, baseline 3; fix the new findings`,
    ]);
  });

  it("reports a new finding of a component without a baseline", () => {
    expect(compare({}, counts(1), components)).toEqual([
      `${where}: 1 found, baseline 0; fix the new findings`,
    ]);
  });

  it("reports a count below the baseline", () => {
    expect(compare(counts(3), {}, components)).toEqual([
      `${where}: 0 found, baseline 3; lower the baseline`,
    ]);
  });

  it("reports the baseline of a removed component", () => {
    expect(compare(counts(3), {}, new Set())).toEqual([
      `${where}: 0 found, baseline 3; the component of the baseline is gone`,
    ]);
  });

  it("reports a baseline file and an entry without a number to keep", () => {
    expect(compare({ [editor]: {} }, {}, components)).toEqual([
      `${editor}: the baseline file has no entry; lower the baseline`,
    ]);
    expect(compare(counts(0), {}, components)).toEqual([
      `${where}: 0 found, baseline 0; lower the baseline`,
    ]);
  });
});

describe("lower", () => {
  it("lowers to the current counts", () => {
    expect(lower(counts(3), counts(1))).toEqual(counts(1));
  });

  it("does not raise a number", () => {
    expect(lower(counts(3), counts(5))).toEqual(counts(3));
  });

  it("does not add an entry", () => {
    const current: Record<string, Record<string, Record<string, number>>> = {
      ...counts(3),
      app: { "app.html": { "helix/no-raw-control": 1 } },
    };
    current[editor]["flow-editor.css"] = { "color-no-hex": 2 };
    expect(lower(counts(3), current)).toEqual(counts(3));
  });

  it("drops a component without findings", () => {
    expect(lower(counts(3), {})).toEqual({});
  });
});
