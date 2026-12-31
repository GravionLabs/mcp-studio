import { defineConfig } from "vitest/config";
import { angularJit } from "./scripts/vitest/angular-jit.mjs";

/** Specs that render a component; they run in the DOM project only. */
const COMPONENT_SPECS = "src/**/*.component.spec.ts";

export default defineConfig({
  test: {
    projects: [
      {
        test: {
          name: "node",
          include: [
            "src/**/*.spec.ts",
            "scripts/**/*.test.ts",
            "e2e/**/*.test.ts",
            "site/tests/**/*.test.ts",
          ],
          exclude: [COMPONENT_SPECS, "**/node_modules/**"],
          environment: "node",
          setupFiles: ["./vitest.setup.ts"],
        },
      },
      {
        plugins: [angularJit()],
        test: {
          name: "dom",
          include: [COMPONENT_SPECS],
          environment: "happy-dom",
          // Node's own `localStorage` would hide the one of happy-dom.
          execArgv: ["--no-experimental-webstorage"],
          setupFiles: ["./vitest.setup.ts", "./src/testing/dom-setup.ts"],
        },
      },
    ],
  },
});
