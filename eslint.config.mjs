import tseslint from "typescript-eslint";
import angular from "angular-eslint";
import helix from "@gravionlabs/helix-lint/eslint";

/**
 * ESLint lints the Angular templates only: oxlint cannot parse them (its JS plugins take no custom
 * parser). TypeScript, including the Angular class rules, is linted by oxlint (`.oxlintrc.json`).
 * Every component template is a `.html` file (`mcp-studio/no-inline-template`), so no
 * inline-template processor is needed. ADR 0006 of GravionLabs/skills, #321.
 * The template rules of helix-lint are part of it; an exception is a `helixAllow` entry with a
 * reason, never a disable comment.
 */
export default tseslint.config(
  {
    ignores: [
      "dist/**",
      // The built site (`pnpm --dir site run build`).
      "site/dist/**",
      "site/.astro/**",
      ".angular/**",
      "node_modules/**",
      ".claude/**",
      ".agents/**",
      "src-tauri/**",
      "crates/**",
      "target/**",
      ".worktrees/**",
      // The lint probe holds deliberate violations; src/testing/lint-probe.spec.ts lints it.
      "src/testing/lint-probe/**",
    ],
  },
  ...helix,
  {
    files: ["**/*.html"],
    linterOptions: { noInlineConfig: true },
    extends: [...angular.configs.templateRecommended, ...angular.configs.templateAccessibility],
  },
);
