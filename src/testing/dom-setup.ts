// Setup of the DOM project (`*.component.spec.ts`): Angular's TestBed on happy-dom.
import { getTestBed } from "@angular/core/testing";
import { BrowserTestingModule, platformBrowserTesting } from "@angular/platform-browser/testing";
import { afterEach } from "vitest";

getTestBed().initTestEnvironment(BrowserTestingModule, platformBrowserTesting(), {
  // A misspelled element or binding fails the test instead of only logging.
  errorOnUnknownElements: true,
  errorOnUnknownProperties: true,
});

// Vitest runs without globals, so TestBed cannot register its own reset.
afterEach(() => {
  getTestBed().resetTestingModule();
  // Node has a `localStorage` of its own that is undefined unless it is given a file.
  globalThis.localStorage?.clear();
});
