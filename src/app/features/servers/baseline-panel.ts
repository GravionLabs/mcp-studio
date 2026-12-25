import { ChangeDetectionStrategy, Component, computed, inject, input, signal } from "@angular/core";
import { FileDialogService } from "../../core/file-dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { type CompareOutcome, compareBaseline, saveBaseline } from "./baseline.model";

/** Saves the definitions of a connected server as a baseline and compares the server with one. */
@Component({
  selector: "app-baseline-panel",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./baseline-panel.html",
  styleUrl: "./baseline-panel.css",
})
export class BaselinePanel {
  readonly serverId = input.required<string>();
  readonly serverName = input.required<string>();

  private readonly services = {
    ipc: inject(TauriIpcService),
    files: inject(FileDialogService),
    toasts: inject(ToastService),
  };
  protected readonly busy = signal(false);
  private readonly compared = signal<{ serverId: string; outcome: CompareOutcome } | null>(null);
  /** The page is reused when the user picks another server, so a result names its server. */
  private readonly outcome = computed(() => {
    const compared = this.compared();
    return compared?.serverId === this.serverId() ? compared.outcome : null;
  });
  protected readonly view = computed(() => {
    const outcome = this.outcome();
    return outcome && "view" in outcome ? outcome.view : null;
  });
  protected readonly error = computed(() => {
    const outcome = this.outcome();
    return outcome && "error" in outcome ? outcome.error : null;
  });

  protected async save(): Promise<void> {
    this.busy.set(true);
    await saveBaseline(this.services, { id: this.serverId(), name: this.serverName() });
    this.busy.set(false);
  }

  protected async compare(): Promise<void> {
    this.busy.set(true);
    const serverId = this.serverId();
    const outcome = await compareBaseline(this.services, serverId);
    if (outcome) this.compared.set({ serverId, outcome });
    this.busy.set(false);
  }
}
