import { signal } from "@angular/core";
import { TestBed } from "@angular/core/testing";
import { describe, expect, it, vi } from "vitest";
import { button, textOf } from "../../../testing/screen";
import { BackupPreview } from "./backup-preview";
import { BackupSettings } from "./backup-settings";

describe("BackupPreview", () => {
  it("names the secrets the file needs and cancels the import", async () => {
    const backup = {
      pending: signal({
        path: "/tmp/w.json",
        changes: { tables: [], missingSecrets: [{ name: "token", usedBy: ["server GitHub"] }] },
      }),
      imported: signal(null),
      busy: signal(false),
      applyImport: vi.fn(),
      cancelImport: vi.fn(),
    };
    TestBed.configureTestingModule({ providers: [{ provide: BackupSettings, useValue: backup }] });
    const fixture = TestBed.createComponent(BackupPreview);
    await fixture.whenStable();
    const page = fixture.nativeElement as HTMLElement;

    expect(textOf(page.querySelector('[aria-label="Import preview"]')!)).toContain(
      "token (server GitHub)",
    );
    button(page, "Cancel").click();
    expect(backup.cancelImport).toHaveBeenCalledOnce();
  });
});
