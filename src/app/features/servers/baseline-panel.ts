import { ChangeDetectionStrategy, Component, computed, inject, input, signal } from "@angular/core";
import { HxButton, HxCheckbox, HxField, HxForm, HxInput, HxTable } from "@gravionlabs/helix-ui";
import { FileDialogService } from "../../core/file-dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { EnvironmentsStore } from "../environments/environments.store";
import {
  type CallRow,
  type CompareOutcome,
  type Pending,
  compareConfirmed,
  pointers,
  saveBaseline,
  saveCalls,
  startCompare,
  startSave,
} from "./baseline.model";

/** Saves the definitions of a connected server as a baseline and compares the server with one. */
@Component({
  selector: "app-baseline-panel",
  imports: [HxButton, HxCheckbox, HxField, HxForm, HxInput, HxTable],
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
  private readonly environments = inject(EnvironmentsStore);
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

  private readonly confirming = signal<Pending | null>(null);
  /** The list of calls to confirm, of the server that is shown. */
  protected readonly pending = computed(() => {
    const pending = this.confirming();
    return pending?.serverId === this.serverId() ? pending : null;
  });

  protected async save(): Promise<void> {
    this.busy.set(true);
    this.confirming.set(
      await startSave(this.services, this.server(), this.environments.activeId()),
    );
    this.busy.set(false);
  }

  protected async compare(): Promise<void> {
    this.busy.set(true);
    const serverId = this.serverId();
    const next = await startCompare(this.services, serverId, this.environments.activeId());
    if (next && "mode" in next) {
      this.confirming.set(next);
      this.compared.set(null);
    } else if (next) {
      this.confirming.set(null);
      this.compared.set({ serverId, outcome: next });
    }
    this.busy.set(false);
  }

  /** Runs what the user confirmed in the list. */
  protected async confirm(): Promise<void> {
    const pending = this.pending();
    if (!pending) return;
    this.busy.set(true);
    if (pending.mode === "save") {
      const chosen = { calls: saveCalls(pending.rows), ignore: pointers(pending.ignore) };
      const environment = this.environments.activeId();
      // The list stays after a cancel or a failure, so nothing has to be chosen again.
      if (await saveBaseline(this.services, this.server(), chosen, environment)) {
        this.confirming.set(null);
      }
    } else {
      const outcome = await compareConfirmed(this.services, pending, this.environments.activeId());
      this.compared.set({ serverId: pending.serverId, outcome });
      this.confirming.set(null);
    }
    this.busy.set(false);
  }

  protected cancel(): void {
    this.confirming.set(null);
  }

  protected change(key: string, patch: Partial<CallRow>): void {
    this.confirming.update(
      (pending) =>
        pending && {
          ...pending,
          rows: pending.rows.map((row) => (row.key === key ? { ...row, ...patch } : row)),
        },
    );
  }

  protected ignoreInAll(ignore: string): void {
    this.confirming.update((pending) =>
      pending?.mode === "save" ? { ...pending, ignore } : pending,
    );
  }

  private server(): { id: string; name: string } {
    return { id: this.serverId(), name: this.serverName() };
  }
}
