/**
 * The Stylelint rules of helix-lint plus one rule of this repository, run by `pnpm lint` on every
 * CSS file below `src/`. An exception is a `helixAllow` entry in `overrides` with a reason, never a
 * disable comment.
 */
export default {
  extends: ["@gravionlabs/helix-lint/stylelint"],
  ignoreDisables: true,
  rules: {
    // Only Helix tokens (`--h-*`) and the size a parent gives to `app-json-view`.
    "declaration-property-value-disallowed-list": [
      { "/.*/": [/var\(\s*--(?!h-|json-max-height\s*[,)])/i] },
      { message: "Only `var(--h-*)` and `var(--json-max-height)` are allowed." },
    ],
  },
};
