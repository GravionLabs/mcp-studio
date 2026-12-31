import { TestBed } from "@angular/core/testing";
import { provideRouter, Router, withComponentInputBinding } from "@angular/router";
import { RouterTestingHarness } from "@angular/router/testing";
import { By } from "@angular/platform-browser";
import { HxSettingsView } from "@gravionlabs/helix-app";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { SettingsPage } from "./settings-page";
import {
  SETTINGS_PAGE_OPENTELEMETRY,
  SETTINGS_PAGE_SHORTCUTS,
  SETTINGS_PAGE_STORAGE_KEY,
} from "./settings-pages";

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
  it("opens the page of the link, also again, and removes it from the address", async () => {
    localStorage.setItem(SETTINGS_PAGE_STORAGE_KEY, SETTINGS_PAGE_OPENTELEMETRY);
    TestBed.configureTestingModule({
      providers: [
        provideRouter([{ path: "settings", component: SettingsPage }], withComponentInputBinding()),
        ...fakeIpc({}).providers,
      ],
    });
    const harness = await RouterTestingHarness.create();
    const follow = async () => {
      await harness.navigateByUrl("/settings?page=shortcuts");
      await settle(harness.fixture);
      await settle(harness.fixture);
    };
    const title = () => textOf(harness.routeNativeElement!.querySelector("h1")!);

    await follow();
    expect(title()).toContain("Keyboard shortcuts");
    expect(TestBed.inject(Router).url).toBe("/settings");

    const stored = () => localStorage.getItem(SETTINGS_PAGE_STORAGE_KEY);
    expect(stored()).toBe(SETTINGS_PAGE_SHORTCUTS);
    harness
      .routeDebugElement!.query(By.directive(HxSettingsView))
      .componentInstance.page.set(SETTINGS_PAGE_OPENTELEMETRY);
    await settle(harness.fixture);
    expect(title()).toContain("OpenTelemetry");

    await follow();
    expect(title()).toContain("Keyboard shortcuts");
  });

  it("names the other command when two have the same keys", async () => {
    localStorage.setItem("mcp-studio.shortcuts", '{"page:flows":"Mod+K"}');
    localStorage.setItem(SETTINGS_PAGE_STORAGE_KEY, SETTINGS_PAGE_SHORTCUTS);
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...fakeIpc({}).providers] });
    const fixture = TestBed.createComponent(SettingsPage);
    await settle(fixture);
    await settle(fixture);

    const page = textOf(fixture.nativeElement as HTMLElement);
    expect(page).toContain("Also used by Open the command palette");
    expect(page).toContain("Also used by Flows");
  });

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
