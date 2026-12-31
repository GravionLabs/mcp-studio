import { defineConfig } from "@playwright/test";

/** The browser test of the demo build (`pnpm test:e2e`): axe-core and the contrast check of Helix. */
export default defineConfig({
  testDir: ".",
  testMatch: "*.spec.ts",
  globalSetup: "./global-setup.ts",
  outputDir: "../tmp/e2e-results",
  forbidOnly: !!process.env["CI"],
  fullyParallel: true,
  reporter: "list",
});
