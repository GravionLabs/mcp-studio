import { describe, expect, it } from "vitest";
import type { LintFinding, LintReport } from "../../core/bindings";
import { countBySeverity, groupByTool, ruleTitle, sections, summarize, worst } from "./lint.model";

const finding = (overrides: Partial<LintFinding> = {}): LintFinding => ({
  tool: "a",
  rule: "vagueDescription",
  severity: "warning",
  message: "m",
  related: [],
  ...overrides,
});

const report = (findings: LintFinding[], toolsChecked = 3): LintReport => ({
  findings,
  toolsChecked,
  totalTokens: 100,
});

describe("groupByTool", () => {
  it("groups findings by tool and keeps the order, server first", () => {
    const groups = groupByTool(
      report([
        finding({ tool: null, rule: "oversizedServer" }),
        finding({ tool: "a", severity: "error", rule: "missingDescription" }),
        finding({ tool: "a", severity: "info", rule: "undescribedParameter" }),
        finding({ tool: "b" }),
      ]),
    );
    expect(groups.map((g) => [g.tool, g.findings.length, g.severity])).toEqual([
      [null, 1, "warning"],
      ["a", 2, "error"],
      ["b", 1, "warning"],
    ]);
  });

  it("is empty without findings", () => {
    expect(groupByTool(report([]))).toEqual([]);
  });
});

describe("sections", () => {
  it("puts the security findings in a group of their own, first", () => {
    const result = sections(
      report([
        finding({ tool: "a" }),
        finding({ tool: "a", rule: "suspiciousText", severity: "error" }),
        finding({ tool: "b", rule: "instructionToModel" }),
      ]),
    );
    expect(result.map((s) => [s.title, s.groups.map((g) => [g.tool, g.severity])])).toEqual([
      [
        "Security",
        [
          ["a", "error"],
          ["b", "warning"],
        ],
      ],
      [null, [["a", "warning"]]],
    ]);
  });

  it("counts the findings about the hints of a tool as security", () => {
    const result = sections(
      report([
        finding({ tool: "a", rule: "contradictoryHint", severity: "error" }),
        finding({ tool: "b", rule: "missingHint", severity: "info" }),
      ]),
    );
    expect(result.map((s) => [s.title, s.groups.map((g) => g.tool)])).toEqual([
      ["Security", ["a", "b"]],
    ]);
  });

  it("leaves out empty sections", () => {
    expect(sections(report([finding()])).map((s) => s.title)).toEqual([null]);
    expect(sections(report([]))).toEqual([]);
  });
});

describe("severity", () => {
  it("finds the worst severity", () => {
    expect(worst([finding({ severity: "info" }), finding({ severity: "warning" })])).toBe(
      "warning",
    );
    expect(worst([finding({ severity: "error" }), finding({ severity: "info" })])).toBe("error");
    expect(worst([])).toBe("info");
  });

  it("counts by severity", () => {
    expect(
      countBySeverity(
        report([
          finding({ severity: "error" }),
          finding({ severity: "warning" }),
          finding({ severity: "warning" }),
        ]),
      ),
    ).toEqual({ error: 1, warning: 2, info: 0 });
  });
});

describe("summarize", () => {
  it("says when nothing was found", () => {
    expect(summarize(report([], 1))).toBe("1 tool checked: no problems found");
  });

  it("counts what was found", () => {
    expect(
      summarize(
        report([
          finding({ severity: "error" }),
          finding({ severity: "warning" }),
          finding({ severity: "warning" }),
          finding({ severity: "info" }),
        ]),
      ),
    ).toBe("3 tools checked: 1 error, 2 warnings, 1 hint");
  });
});

describe("ruleTitle", () => {
  it("has a title for every rule", () => {
    expect(ruleTitle("overlappingTools")).toBe("Overlapping tools");
    expect(ruleTitle("missingRequired")).toBe("No required parameters");
    expect(ruleTitle("instructionToModel")).toBe("Instruction to the model");
    expect(ruleTitle("suspiciousText")).toBe("Suspicious text");
    expect(ruleTitle("undeclaredOutput")).toBe("Undeclared output");
    expect(ruleTitle("contradictoryHint")).toBe("Contradictory hint");
    expect(ruleTitle("missingHint")).toBe("Missing hint");
    expect(ruleTitle("nameCollision")).toBe("Name collision");
  });
});
