import type { AfterViewInit, OnInit, TemplateRef } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  DestroyRef,
  ElementRef,
  effect,
  inject,
  input,
  signal,
  viewChild,
} from "@angular/core";
import { ActivatedRoute, Router } from "@angular/router";
import { HxSettingsRegistry, HxSettingsView } from "@gravionlabs/helix-app";
import { KEY_VALUE_STORE } from "../../core/storage";
import { StudioCommands } from "../commands/studio-commands.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { TraceExportSettings } from "../traces/trace-export-settings";
import { KeyValueEditor } from "../../ui/key-value-editor/key-value-editor";
import { BackupPreview } from "./backup-preview";
import { BackupSettings } from "./backup-settings";
import { McpRegistrySettings } from "./mcp-registry-settings";
import { RetentionSettings } from "./retention-settings";
import {
  loadCollapsedGroups,
  loadSettingsPage,
  registerStudioSettings,
  saveCollapsedGroups,
  saveSettingsPage,
} from "./settings-pages";

/**
 * The settings tab: Helix's settings view with the shared pages and the app's own.
 */
@Component({
  selector: "app-settings-page",
  imports: [HxSettingsView, KeyValueEditor, BackupPreview],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./settings-page.html",
  styleUrl: "./settings-page.css",
  providers: [RetentionSettings, BackupSettings],
})
export class SettingsPage implements OnInit, AfterViewInit {
  private readonly tabs = inject(WorkspaceTabsService);
  private readonly registry = inject(HxSettingsRegistry);
  private readonly commands = inject(StudioCommands);
  private readonly router = inject(Router);
  private readonly route = inject(ActivatedRoute);
  private readonly store = inject(KEY_VALUE_STORE);
  private readonly destroyRef = inject(DestroyRef);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly retention = inject(RetentionSettings);
  private readonly backup = inject(BackupSettings);
  protected readonly traceExport = inject(TraceExportSettings);
  private readonly mcpRegistry = inject(McpRegistrySettings);
  private readonly backupPreview = viewChild.required<TemplateRef<unknown>>("backupPreview");
  private readonly traceExportHeaders =
    viewChild.required<TemplateRef<unknown>>("traceExportHeaders");

  /** The page a link asks for, from the query parameter `page`. */
  // The signal `page` below has the name already.
  // oxlint-disable-next-line @angular-eslint/no-input-rename
  readonly linkedPage = input<string | undefined>(undefined, { alias: "page" });
  protected readonly page = signal(loadSettingsPage(this.store));
  protected readonly collapsed = signal(loadCollapsedGroups(this.store));
  constructor() {
    this.tabs.open({ id: "settings", title: "Settings", route: "/settings" });
    effect(() => {
      const linked = this.linkedPage();
      if (!linked) return;
      this.page.set(linked);
      // Without the parameter, the same link opens the page again after the user left it.
      void this.router.navigate([], {
        relativeTo: this.route,
        queryParams: { page: null },
        queryParamsHandling: "merge",
        replaceUrl: true,
      });
    });
    effect(() => saveSettingsPage(this.store, this.page()));
    effect(() => saveCollapsedGroups(this.store, this.collapsed()));
  }

  ngOnInit(): void {
    this.retention.load();
    void this.traceExport.load();
    void this.mcpRegistry.load();
  }

  ngAfterViewInit(): void {
    this.destroyRef.onDestroy(
      registerStudioSettings(this.registry, {
        commands: this.commands.fixed,
        retention: this.retention,
        backup: this.backup,
        backupPreview: this.backupPreview(),
        traceExport: this.traceExport,
        traceExportHeaders: this.traceExportHeaders(),
        mcpRegistry: this.mcpRegistry,
        hasEmptyNumberField: () =>
          [...this.host.nativeElement.querySelectorAll<HTMLInputElement>("hx-input-number input")]
            .map((input) => input.value.trim())
            .includes(""),
      }),
    );
  }
}
