import { Injectable, inject, signal } from "@angular/core";
import type { WorkspaceChanges } from "../../core/bindings";
import { FileDialogService } from "../../core/file-dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";

/** A workspace file that was read and is waiting for the user to confirm the import. */
export interface PendingImport {
  path: string;
  changes: WorkspaceChanges;
}

/** The state behind the Backup page: saving the workspace, and importing one after a preview. */
@Injectable()
export class BackupSettings {
  private readonly ipc = inject(TauriIpcService);
  private readonly files = inject(FileDialogService);
  private readonly toasts = inject(ToastService);

  private readonly running = signal(false);
  private readonly waiting = signal<PendingImport | null>(null);
  private readonly done = signal<WorkspaceChanges | null>(null);

  readonly busy = this.running.asReadonly();
  readonly pending = this.waiting.asReadonly();
  /** What the last import did; shown so the secrets it still needs can be entered. */
  readonly imported = this.done.asReadonly();

  async exportWorkspace(): Promise<void> {
    const path = await this.files.pickSavePath("mcp-studio-workspace.json");
    if (!path) return;
    this.running.set(true);
    try {
      await this.ipc.workspaceExport(path);
      this.toasts.info("Workspace saved. The file names secrets but holds none of their values.");
    } catch (error) {
      this.toasts.fail("Could not save the workspace", error);
    } finally {
      this.running.set(false);
    }
  }

  /** Reads a workspace file and shows what importing it would do; nothing changes yet. */
  async chooseImport(): Promise<void> {
    const path = await this.files.pickOpenPath();
    if (!path) return;
    this.running.set(true);
    this.done.set(null);
    try {
      this.waiting.set({ path, changes: await this.ipc.workspacePreview(path) });
    } catch (error) {
      this.waiting.set(null);
      this.toasts.fail("Could not read the workspace file", error);
    } finally {
      this.running.set(false);
    }
  }

  cancelImport(): void {
    this.waiting.set(null);
  }

  async applyImport(): Promise<void> {
    const pending = this.waiting();
    if (!pending) return;
    this.running.set(true);
    try {
      this.done.set(await this.ipc.workspaceImport(pending.path));
      this.waiting.set(null);
      this.toasts.info("Workspace imported.");
    } catch (error) {
      this.toasts.fail("Could not import the workspace", error);
    } finally {
      this.running.set(false);
    }
  }
}
