/** One thing a check found in a view. */
export interface Finding {
  view: string;
  theme: string;
  /** `axe`, `contrast` (below 3:1) or `not-measured` (the check of Helix could not decide). */
  check: string;
  /** The rule of axe-core, or why the control could not be measured; empty for `contrast`. */
  rule: string;
  selector: string;
}

/**
 * A finding that stays, in `baseline.json`. `selector` is a regular expression over the whole
 * selector; an entry without `view` or `theme` holds in every one.
 */
export interface Entry {
  check: string;
  rule: string;
  selector: string;
  view?: string;
  theme?: string;
  reason: string;
}

function covers(entry: Entry, finding: Finding): boolean {
  return (
    entry.check === finding.check &&
    entry.rule === finding.rule &&
    (entry.view === undefined || entry.view === finding.view) &&
    (entry.theme === undefined || entry.theme === finding.theme) &&
    new RegExp(`^(?:${entry.selector})$`).test(finding.selector)
  );
}

/** The findings that no entry covers. An entry without a reason covers nothing. */
export function unexpected(findings: readonly Finding[], entries: readonly Entry[]): Finding[] {
  return findings.filter(
    (finding) => !entries.some((entry) => entry.reason.trim() && covers(entry, finding)),
  );
}

/** The entries that cover no finding of the whole run, and those without a reason. */
export function stale(findings: readonly Finding[], entries: readonly Entry[]): Entry[] {
  return entries.filter(
    (entry) => !entry.reason.trim() || !findings.some((finding) => covers(entry, finding)),
  );
}
