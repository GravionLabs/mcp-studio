import type { AfterViewInit, OnInit, TemplateRef } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  DestroyRef,
  ElementRef,
  effect,
  inject,
  signal,
  viewChild,
} from "@angular/core";
import { HxSettingsRegistry, HxSettingsView } from "@gravionlabs/helix-app";
import { KEY_VALUE_STORE } from "../../core/storage";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { TraceExport } from "../traces/trace-export";
import { BackupPreview } from "./backup-preview";
import { BackupSettings } from "./backup-settings";
import { RetentionSettings } from "./retention-settings";
import {
  loadCollapsedGroups,
  loadSettingsPage,
  registerStudioSettings,
  saveCollapsedGroups,
  saveSettingsPage,
} from "./settings-pages";

/**
 * The settings tab: Helix's settings view with the shared pages and the app's own. The app's content that has
 * no page of its own yet (OpenTelemetry export) is the `legacy` page.
 */
@Component({
  selector: "app-settings-page",
  imports: [HxSettingsView, TraceExport, BackupPreview],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./settings-page.html",
  styleUrl: "./settings-page.css",
  providers: [RetentionSettings, BackupSettings],
})
export class SettingsPage implements OnInit, AfterViewInit {
  private readonly tabs = inject(WorkspaceTabsService);
  private readonly registry = inject(HxSettingsRegistry);
  private readonly store = inject(KEY_VALUE_STORE);
  private readonly destroyRef = inject(DestroyRef);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly retention = inject(RetentionSettings);
  private readonly backup = inject(BackupSettings);
  private readonly backupPreview = viewChild.required<TemplateRef<unknown>>("backupPreview");
  private readonly legacy = viewChild.required<TemplateRef<unknown>>("legacy");

  protected readonly page = signal(loadSettingsPage(this.store));
  protected readonly collapsed = signal(loadCollapsedGroups(this.store));
  constructor() {
    this.tabs.open({ id: "settings", title: "Settings", route: "/settings" });
    effect(() => saveSettingsPage(this.store, this.page()));
    effect(() => saveCollapsedGroups(this.store, this.collapsed()));
  }

  ngOnInit(): void {
    this.retention.load();
  }

  ngAfterViewInit(): void {
    this.destroyRef.onDestroy(
      registerStudioSettings(this.registry, {
        legacy: this.legacy(),
        retention: this.retention,
        backup: this.backup,
        backupPreview: this.backupPreview(),
        hasEmptyNumberField: () =>
          [...this.host.nativeElement.querySelectorAll<HTMLInputElement>("hx-input-number input")]
            .map((input) => input.value.trim())
            .includes(""),
      }),
    );
  }
}
