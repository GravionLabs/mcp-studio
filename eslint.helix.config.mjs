import helix from "@gravionlabs/helix-lint/eslint";

/**
 * The template rules of helix-lint, run by `scripts/lint/helix-ratchet.mjs` against a baseline.
 * A separate config, so that `eslint.config.mjs` keeps failing on its own rules without one.
 */
export default [...helix];
