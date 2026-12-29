import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, settle } from "../../../testing/screen";
import { SettingsPage } from "./settings-page";
import { SETTINGS_PAGE_OPENTELEMETRY, SETTINGS_PAGE_STORAGE_KEY } from "./settings-pages";

async function openTelemetry(answers: CannedAnswers) {
  localStorage.setItem(SETTINGS_PAGE_STORAGE_KEY, SETTINGS_PAGE_OPENTELEMETRY);
  const ipc = fakeIpc(answers);
  TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
  const fixture = TestBed.createComponent(SettingsPage);
  await settle(fixture);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  return { fixture, page, headers: page.querySelector("app-key-value-editor")!.parentElement! };
}

describe("SettingsPage", () => {
  it("disables the header editor while the stored export config is unknown", async () => {
    const { headers } = await openTelemetry({});

    expect(headers.hasAttribute("inert")).toBe(true);
  });

  it("enables the header editor once the config is loaded, and adds a header", async () => {
    const { fixture, page, headers } = await openTelemetry({
      traceExportConfig: { enabled: false, endpoint: "", headers: {} },
      traceExportStatus: {
        lastAttemptAt: null,
        lastSuccessAt: null,
        lastError: null,
        exported: 0,
      },
    });
    expect(headers.hasAttribute("inert")).toBe(false);

    button(page, "+ Add").click();
    await settle(fixture);

    expect(page.querySelector('[aria-label="Name, row 1"]')).not.toBeNull();
  });
});
