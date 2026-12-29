/**
 * The compare logic of the helix-lint ratchet, without I/O. Counts are
 * `{ component: { file: { rule: number } } }`; a component is a path such as `features/flows/flow-editor`.
 */

const APP = "src/app/";

/** The component a source file belongs to: its path below `src/app/` (or `src/`) without extension. */
export function componentOf(path) {
  const below = path.startsWith(APP) ? path.slice(APP.length) : path.replace(/^src\//, "");
  return below.replace(/\.[^./]+$/, "");
}

/** Counts `{ path, rule }` findings per component, file name and rule. */
export function countFindings(findings) {
  const counts = {};
  for (const { path, rule } of findings) {
    const file = path.slice(path.lastIndexOf("/") + 1);
    const files = (counts[componentOf(path)] ??= {});
    const rules = (files[file] ??= {});
    rules[rule] = (rules[rule] ?? 0) + 1;
  }
  return counts;
}

const sortedKeys = (...objects) =>
  [...new Set(objects.flatMap((object) => Object.keys(object ?? {})))].sort((a, b) =>
    a.localeCompare(b),
  );

/**
 * The reasons why `current` does not match `baseline`: more findings, fewer findings, and baseline
 * entries of a component that is not in `components`. Empty when they are equal.
 */
export function compare(baseline, current, components) {
  const messages = [];
  for (const component of sortedKeys(baseline, current)) {
    const recorded = baseline[component];
    const found = current[component];
    const removed = !components.has(component);
    const entries = sortedKeys(recorded, found).flatMap((file) =>
      sortedKeys(recorded?.[file], found?.[file]).map((rule) => ({
        where: `${component}: ${rule} in ${file}`,
        was: recorded?.[file]?.[rule] ?? 0,
        now: found?.[file]?.[rule] ?? 0,
      })),
    );
    for (const { where, was, now } of entries) {
      const numbers = `${now} found, baseline ${was}`;
      if (removed) messages.push(`${where}: ${numbers}; the component of the baseline is gone`);
      else if (now > was) messages.push(`${where}: ${numbers}; fix the new findings`);
      else if (now !== was || was === 0) messages.push(`${where}: ${numbers}; lower the baseline`);
    }
    if (recorded && entries.length === 0) {
      messages.push(`${component}: the baseline file has no entry; lower the baseline`);
    }
  }
  return messages;
}

/**
 * The baseline lowered to the current counts. No number is raised and no entry is added; an entry
 * without findings, and a component without entries, is left out.
 */
export function lower(baseline, current) {
  const lowered = {};
  for (const [component, files] of Object.entries(baseline)) {
    for (const [file, rules] of Object.entries(files)) {
      for (const [rule, was] of Object.entries(rules)) {
        const count = Math.min(was, current[component]?.[file]?.[rule] ?? 0);
        if (count > 0) ((lowered[component] ??= {})[file] ??= {})[rule] = count;
      }
    }
  }
  return lowered;
}
