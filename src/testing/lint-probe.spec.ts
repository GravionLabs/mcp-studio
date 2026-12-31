import { execFileSync } from "node:child_process";
import { ESLint } from "eslint";
import { describe, expect, it } from "vitest";
import stylelint from "stylelint";

/**
 * #321: oxlint runs the Angular class rules through an alpha JS plugin and the type-aware rules
 * through oxlint-tsgolint, ESLint the template rules. `lint-probe/` holds deliberate violations
 * (left out of `pnpm lint`); this spec lints it and expects every rule id, so a JS plugin, tsgolint
 * or config regression fails here instead of linting nothing. The helix-lint presets are probed
 * through `eslint.config.mjs` and `stylelint.config.mjs`, which shows that both are loaded.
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

/** The sorted rule ids ESLint reports for one file, through `eslint.config.mjs`. */
async function eslint(path: string): Promise<string[]> {
  const [result] = await new ESLint({ ignore: false }).lintFiles([path]);
  return (result?.messages ?? []).map((m) => m.ruleId ?? "").sort((a, b) => a.localeCompare(b));
}

describe("lint probe", () => {
  it("oxlint reports the Angular class, type-aware and inline violations", () => {
    const codes = oxlint().map((d) => `${d.filename.replace(`${PROBE}/`, "")} ${d.code}`);
    expect(codes.sort((a, b) => a.localeCompare(b))).toEqual([
      "inline-styles.component.ts mcp-studio(no-inline-styles)",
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
    expect(await eslint(`${PROBE}/probe.component.html`)).toEqual([
      "@angular-eslint/template/alt-text",
      "@angular-eslint/template/click-events-have-key-events",
      "@angular-eslint/template/interactive-supports-focus",
    ]);
  }, 60_000);

  it("ESLint reports one finding per helix template rule", async () => {
    expect(await eslint(`${PROBE}/helix-probe.component.html`)).toEqual([
      "helix/button-look",
      "helix/form-directive",
      "helix/no-raw-control",
      "helix/one-primary-button",
    ]);
  }, 60_000);

  it("Stylelint reports one finding per style rule", async () => {
    const { results } = await stylelint.lint({ files: `${PROBE}/helix-probe.css` });
    const rules = results.flatMap(({ warnings }) => warnings.map(({ rule }) => rule));
    expect(rules.sort((a, b) => a.localeCompare(b))).toEqual([
      "color-no-hex",
      "declaration-property-value-allowed-list",
      "declaration-property-value-disallowed-list",
      "function-disallowed-list",
      "property-disallowed-list",
      "selector-disallowed-list",
    ]);
  }, 60_000);

  it("neither linter obeys a disable comment", async () => {
    const [template] = await new ESLint().lintText(
      "<!-- eslint-disable -->\n<textarea></textarea>\n",
      { filePath: "src/app/probe.html" },
    );
    expect(template?.messages.map((m) => m.ruleId)).toContain("helix/no-raw-control");
    const { results } = await stylelint.lint({
      code: "/* stylelint-disable */\n.hex {\n  color: #fff;\n}\n",
      codeFilename: "src/app/probe.css",
    });
    expect(results[0]?.warnings.map((w) => w.rule)).toEqual(["color-no-hex"]);
  }, 60_000);
});
