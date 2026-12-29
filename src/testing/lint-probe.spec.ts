import { execFileSync } from "node:child_process";
import { ESLint } from "eslint";
import { describe, expect, it } from "vitest";
import { lintStyles, lintTemplates } from "../../scripts/lint/helix-ratchet.mjs";

/**
 * #321: oxlint runs the Angular class rules through an alpha JS plugin and the type-aware rules
 * through oxlint-tsgolint, ESLint the template rules. `lint-probe/` holds deliberate violations
 * (left out of `pnpm lint`); this spec lints it and expects every rule id, so a JS plugin, tsgolint
 * or config regression fails here instead of linting nothing. The helix ratchet (#520) is probed
 * through its own configs, which shows that both helix-lint presets are loaded.
 */
const PROBE = "src/testing/lint-probe";

interface OxlintReport {
  diagnostics: { code: string; filename: string; severity: string }[];
}

function oxlint(): OxlintReport["diagnostics"] {
  let out: string;
  try {
    out = execFileSync("node_modules/.bin/oxlint", ["-f", "json", PROBE], { encoding: "utf8" });
  } catch (error) {
    // oxlint exits 1 when it reports errors; the report is still on stdout.
    out = (error as { stdout: string }).stdout;
  }
  return (JSON.parse(out) as OxlintReport).diagnostics;
}

describe("lint probe", () => {
  it("oxlint reports the Angular class, type-aware and inline-template violations", () => {
    const codes = oxlint().map((d) => `${d.filename.replace(`${PROBE}/`, "")} ${d.code}`);
    expect(codes.sort((a, b) => a.localeCompare(b))).toEqual([
      "inline-template.component.ts mcp-studio(no-inline-template)",
      "probe.component.ts @angular-eslint(component-selector)",
      "probe.component.ts @angular-eslint(no-empty-lifecycle-method)",
      "probe.component.ts @angular-eslint(no-output-on-prefix)",
      "probe.component.ts @angular-eslint(prefer-inject)",
      "probe.component.ts @angular-eslint(use-lifecycle-interface)",
      "probe.component.ts typescript(no-floating-promises)",
    ]);
  }, 60_000);

  it("ESLint reports the template violations", async () => {
    const [result] = await new ESLint({ ignore: false }).lintFiles([
      `${PROBE}/probe.component.html`,
    ]);
    expect(result.messages.map((m) => m.ruleId ?? "").sort((a, b) => a.localeCompare(b))).toEqual([
      "@angular-eslint/template/alt-text",
      "@angular-eslint/template/click-events-have-key-events",
      "@angular-eslint/template/interactive-supports-focus",
    ]);
  }, 60_000);

  it("the helix ratchet reports one finding per template rule", async () => {
    const findings = await lintTemplates([`${PROBE}/helix-probe.component.html`]);
    expect(findings.map((f) => f.rule).sort((a, b) => a.localeCompare(b))).toEqual([
      "helix/button-look",
      "helix/form-directive",
      "helix/no-raw-control",
      "helix/one-primary-button",
    ]);
  }, 60_000);

  it("the helix ratchet reports one finding per style rule", async () => {
    const findings = await lintStyles([`${PROBE}/helix-probe.css`]);
    expect(findings.map((f) => f.rule).sort((a, b) => a.localeCompare(b))).toEqual([
      "color-no-hex",
      "declaration-property-value-allowed-list",
      "declaration-property-value-disallowed-list",
      "function-disallowed-list",
      "selector-disallowed-list",
    ]);
  }, 60_000);

  it("the helix ratchet lints the inline styles of a component", async () => {
    const findings = await lintStyles([`${PROBE}/helix-probe.component.ts`]);
    expect(findings).toEqual([
      {
        path: `${PROBE}/helix-probe.component.ts`,
        rule: "declaration-property-value-disallowed-list",
      },
    ]);
  }, 60_000);
});
