/**
 * Runs helix-lint (ESLint on the templates, Stylelint on the CSS files and inline `styles`) and
 * compares the findings with `helix-baseline/`, one file per component. `--lower` lowers the
 * baseline to the current counts. See CONTRIBUTING.md.
 */
import { existsSync, globSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { fileURLToPath } from "node:url";
import { ESLint } from "eslint";
import stylelint from "stylelint";
import ts from "typescript";
import { compare, componentOf, countFindings, lower } from "./helix-ratchet.model.mjs";

const ROOT = resolve(fileURLToPath(new URL("../..", import.meta.url)));
const BASELINE = join(ROOT, "scripts/lint/helix-baseline");

const posix = (path) => path.split(sep).join("/");
const read = (path) => readFileSync(join(ROOT, path), "utf8");
const find = (pattern) => globSync(pattern, { cwd: ROOT }).map(posix).sort();

/** The text of the `styles` of every decorator object in a TypeScript file. */
function inlineStyles(path) {
  const source = ts.createSourceFile(path, read(path), ts.ScriptTarget.Latest);
  const styles = [];
  const visit = (node) => {
    if (ts.isDecorator(node) && ts.isCallExpression(node.expression)) {
      const [options] = node.expression.arguments;
      for (const property of options?.properties ?? []) {
        if (property.name?.getText(source) !== "styles") continue;
        const value = property.initializer;
        for (const part of value && ts.isArrayLiteralExpression(value) ? value.elements : [value]) {
          if (!part || !ts.isStringLiteralLike(part)) {
            throw new Error(`${path}: \`styles\` must be plain text to be linted`);
          }
          styles.push(part.text);
        }
      }
    }
    ts.forEachChild(node, visit);
  };
  visit(source);
  return styles;
}

/** The findings `{ path, rule }` of the helix template rules in the given `.html` files. */
export async function lintTemplates(paths) {
  const eslint = new ESLint({
    cwd: ROOT,
    overrideConfigFile: join(ROOT, "eslint.helix.config.mjs"),
    // A disable comment would hide a finding from the ratchet.
    allowInlineConfig: false,
    ignore: false,
  });
  const results = paths.length === 0 ? [] : await eslint.lintFiles(paths);
  return results.flatMap(({ filePath, messages }) => {
    const path = posix(relative(ROOT, filePath));
    return messages.map(({ fatal, ruleId, message }) => {
      if (fatal || !ruleId) throw new Error(`${path}: ${message}`);
      return { path, rule: ruleId };
    });
  });
}

/** The findings `{ path, rule }` of the Stylelint rules in `.css` files and inline `styles`. */
export async function lintStyles(paths) {
  const findings = [];
  for (const path of paths) {
    for (const code of path.endsWith(".ts") ? inlineStyles(path) : [read(path)]) {
      const { results } = await stylelint.lint({
        code,
        codeFilename: join(ROOT, path),
        configFile: join(ROOT, "stylelint.helix.config.mjs"),
        ignoreDisables: true,
      });
      for (const { warnings, invalidOptionWarnings, parseErrors } of results) {
        const broken = [...invalidOptionWarnings, ...parseErrors];
        broken.push(...warnings.filter(({ rule }) => rule === "CssSyntaxError"));
        if (broken.length > 0) throw new Error(`${path}: ${broken[0].text}`);
        findings.push(...warnings.map(({ rule }) => ({ path, rule })));
      }
    }
  }
  return findings;
}

function readBaseline() {
  const baseline = {};
  for (const file of globSync("**/*.json", { cwd: BASELINE }).map(posix)) {
    baseline[file.slice(0, -".json".length)] = JSON.parse(
      readFileSync(join(BASELINE, file), "utf8"),
    );
  }
  return baseline;
}

/** JSON with sorted keys, so that the same counts give the same file. */
export function toJson(value) {
  const sorted = (_, entry) =>
    entry && typeof entry === "object"
      ? Object.fromEntries(Object.entries(entry).sort(([a], [b]) => a.localeCompare(b)))
      : entry;
  return `${JSON.stringify(value, sorted, 2)}\n`;
}

function writeBaseline(before, after) {
  for (const component of Object.keys(before)) {
    const file = join(BASELINE, `${component}.json`);
    if (after[component]) {
      mkdirSync(dirname(file), { recursive: true });
      writeFileSync(file, toJson(after[component]));
    } else if (existsSync(file)) {
      rmSync(file);
    }
  }
}

/** The current counts, and the components that exist. */
export async function collect() {
  const sources = find("src/app/**/*.{html,css,ts}").filter((p) => !/\.(spec|d)\.ts$/.test(p));
  const styles = [
    ...find("src/**/*.css").filter((path) => !path.startsWith("src/testing/lint-probe/")),
    ...sources.filter((path) => path.endsWith(".ts")),
  ];
  const findings = [
    ...(await lintTemplates(sources.filter((path) => path.endsWith(".html")))),
    ...(await lintStyles(styles)),
  ];
  return {
    counts: countFindings(findings),
    components: new Set([...sources, ...styles].map(componentOf)),
  };
}

async function main(args) {
  if (args.some((arg) => arg !== "--lower")) {
    throw new Error("usage: node scripts/lint/helix-ratchet.mjs [--lower]");
  }
  const { counts, components } = await collect();
  let baseline = readBaseline();
  if (args.includes("--lower")) {
    // A component that is gone has no findings, so its file is removed.
    const lowered = lower(baseline, counts);
    writeBaseline(baseline, lowered);
    baseline = lowered;
  }
  const messages = compare(baseline, counts, components);
  if (messages.length === 0) return;
  console.error(`helix-lint ratchet (CONTRIBUTING.md):\n  ${messages.join("\n  ")}`);
  console.error("Lower the baseline with `pnpm lint:helix:lower`; it never raises a number.");
  process.exitCode = 1;
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  await main(process.argv.slice(2));
}
