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
import type { WorkspaceChanges } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { FileDialogService } from "../../core/file-dialog.service";
import { KEY_VALUE_STORE } from "../../core/storage";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { TraceExport } from "../traces/trace-export";
import { RetentionSettings } from "./retention-settings";
import {
  describeSecret,
  describeTable,
  hasChanges,
  moreNames,
  tablesWithRows,
} from "./settings.model";
import {
  loadCollapsedGroups,
  loadSettingsPage,
  registerStudioSettings,
  saveCollapsedGroups,
  saveSettingsPage,
} from "./settings-pages";

/** A workspace file that was read and is waiting for the user to confirm the import. */
interface PendingImport {
  path: string;
  changes: WorkspaceChanges;
}

/**
 * The settings tab: Helix's settings view with the shared pages and the app's own. The app's content that has
 * no page of its own yet (backup, OpenTelemetry export) is the `legacy` page.
 */
@Component({
  selector: "app-settings-page",
  imports: [HxSettingsView, TraceExport],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./settings-page.html",
  styleUrl: "./settings-page.css",
  providers: [RetentionSettings],
})
export class SettingsPage implements OnInit, AfterViewInit {
  private readonly ipc = inject(TauriIpcService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  private readonly files = inject(FileDialogService);
  private readonly tabs = inject(WorkspaceTabsService);
  private readonly registry = inject(HxSettingsRegistry);
  private readonly store = inject(KEY_VALUE_STORE);
  private readonly destroyRef = inject(DestroyRef);
  private readonly host = inject<ElementRef<HTMLElement>>(ElementRef);
  private readonly retention = inject(RetentionSettings);
  private readonly legacy = viewChild.required<TemplateRef<unknown>>("legacy");

  protected readonly page = signal(loadSettingsPage(this.store));
  protected readonly collapsed = signal(loadCollapsedGroups(this.store));
  protected readonly busy = signal(false);
  protected readonly pending = signal<PendingImport | null>(null);
  /** What the last import did; shown so the secrets it still needs can be entered. */
  protected readonly imported = signal<WorkspaceChanges | null>(null);
  protected readonly describeTable = describeTable;
  protected readonly describeSecret = describeSecret;
  protected readonly moreNames = moreNames;
  protected readonly tablesWithRows = tablesWithRows;
  protected readonly hasChanges = hasChanges;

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
        hasEmptyNumberField: () =>
          [...this.host.nativeElement.querySelectorAll<HTMLInputElement>("hx-input-number input")]
            .map((input) => input.value.trim())
            .includes(""),
      }),
    );
  }

  protected async exportWorkspace(): Promise<void> {
    const path = await this.files.pickSavePath("mcp-studio-workspace.json");
    if (!path) return;
    this.busy.set(true);
    try {
      await this.ipc.workspaceExport(path);
      this.toasts.info("Workspace saved. The file names secrets but holds none of their values.");
    } catch (error) {
      this.toasts.fail("Could not save the workspace", error);
    } finally {
      this.busy.set(false);
    }
  }

  /** Reads a workspace file and shows what importing it would do; nothing changes yet. */
  protected async chooseImport(): Promise<void> {
    const path = await this.files.pickOpenPath();
    if (!path) return;
    this.busy.set(true);
    this.imported.set(null);
    try {
      this.pending.set({ path, changes: await this.ipc.workspacePreview(path) });
    } catch (error) {
      this.pending.set(null);
      this.toasts.fail("Could not read the workspace file", error);
    } finally {
      this.busy.set(false);
    }
  }

  protected cancelImport(): void {
    this.pending.set(null);
  }

  protected async applyImport(): Promise<void> {
    const pending = this.pending();
    if (!pending) return;
    this.busy.set(true);
    try {
      this.imported.set(await this.ipc.workspaceImport(pending.path));
      this.pending.set(null);
      this.toasts.info("Workspace imported.");
    } catch (error) {
      this.toasts.fail("Could not import the workspace", error);
    } finally {
      this.busy.set(false);
    }
  }
}
