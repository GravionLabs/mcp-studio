/**
 * The Stylelint rules of helix-lint plus one rule of this repository, run by
 * `scripts/lint/helix-ratchet.mjs` against a baseline.
 */
export default {
  extends: ["@gravionlabs/helix-lint/stylelint"],
  rules: {
    // Only Helix tokens (`--h-*`) and the size a parent gives to `app-json-view`.
    "declaration-property-value-disallowed-list": [
      { "/.*/": [/var\(\s*--(?!h-|json-max-height\s*[,)])/i] },
      { message: "Only `var(--h-*)` and `var(--json-max-height)` are allowed." },
    ],
  },
};
