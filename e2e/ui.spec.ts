import { readFileSync } from "node:fs";
import { join } from "node:path";
import { AxeBuilder } from "@axe-core/playwright";
import { measureControlContrast } from "@gravionlabs/helix-lint/contrast";
import type { ControlContrast } from "@gravionlabs/helix-lint/contrast";
import { expect, test } from "@playwright/test";
import type { Browser } from "@playwright/test";
import { openPage, showView, THEMES } from "../scripts/screenshots/app.mjs";
import { stale, unexpected } from "./baseline";
import type { Entry, Finding } from "./baseline";
import { VIEWS } from "./views";
import type { View } from "./views";

const BASELINE = JSON.parse(
  readFileSync(join(import.meta.dirname, "baseline.json"), "utf8"),
) as Entry[];
const WCAG = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

/** What axe-core and the check of Helix find in one view in one theme. */
async function check(browser: Browser, view: View, theme: string): Promise<Finding[]> {
  const { context, page, errors } = await openPage(browser, view, theme);
  try {
    await showView(page, errors, process.env["APP_URL"] ?? "", view);
    const at = { view: view.name, theme };
    const { violations } = await new AxeBuilder({ page }).withTags(WCAG).analyze();
    const { failed, notMeasured }: ControlContrast = await page.evaluate(measureControlContrast);
    return [
      ...violations.flatMap(({ id, nodes }) =>
        nodes.map((node) => ({ ...at, check: "axe", rule: id, selector: node.target.join(" ") })),
      ),
      ...failed.map(({ selector, color, surface, ratio }) => ({
        ...at,
        check: "contrast",
        rule: "",
        selector,
        detail: `${color} on ${surface} is ${ratio}:1`,
      })),
      ...notMeasured.map(({ selector, reason }) => ({
        ...at,
        check: "not-measured",
        rule: reason,
        selector,
      })),
    ];
  } finally {
    await context.close();
  }
}

test("the views pass axe-core and the contrast check of Helix, light and dark", async ({
  browser,
}) => {
  test.setTimeout(180_000);
  const findings: Finding[] = [];
  for (const view of VIEWS) {
    for (const theme of THEMES) {
      await test.step(`${view.name}, ${theme}`, async () => {
        findings.push(...(await check(browser, view, theme)));
      });
    }
  }

  expect.soft(unexpected(findings, BASELINE), "findings that are not in baseline.json").toEqual([]);
  expect(stale(findings, BASELINE), "stale entries of baseline.json").toEqual([]);
});
