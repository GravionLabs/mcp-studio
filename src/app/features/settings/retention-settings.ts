import { Injectable, computed, inject, signal } from "@angular/core";
import type { RetentionPolicy, StorageInfo } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { describeStorage, parseRetention, toRetentionForm } from "./settings.model";

type Limit = keyof RetentionPolicy;
type Limits = Record<Limit, number>;

/** What the items show, disabled, while the policy is unknown. */
const DEFAULT_LIMITS = toLimits({});

function toLimits(policy: RetentionPolicy): Limits {
  const form = toRetentionForm(policy);
  return { maxAgeDays: Number(form.maxAgeDays), maxMessages: Number(form.maxMessages) };
}

/**
 * The state behind the History and Storage pages. A changed limit is only staged; `save` stores both at once,
 * because the backend deletes older history as soon as it gets them.
 */
@Injectable()
export class RetentionSettings {
  private readonly ipc = inject(TauriIpcService);
  private readonly dialogs = inject(DialogService);
  private readonly toasts = inject(ToastService);

  private readonly policy = signal<Limits | null>(null);
  private readonly staged = signal<Partial<Limits>>({});
  private readonly storage = signal<StorageInfo | null>(null);
  private readonly running = signal(false);

  readonly busy = this.running.asReadonly();
  /** False until the stored policy is known: nothing may be saved over an unknown one. */
  readonly loaded = computed(() => this.policy() !== null);
  readonly dirty = computed(() => {
    const policy = this.policy();
    if (!policy) return false;
    const staged = this.staged();
    return (Object.keys(staged) as Limit[]).some((limit) => staged[limit] !== policy[limit]);
  });
  readonly storageText = computed(() => {
    const info = this.storage();
    return info ? describeStorage(info) : "Loading…";
  });

  load(): void {
    this.ipc.retentionGet().then(
      (policy) => this.policy.set(toLimits(policy)),
      (error: unknown) => this.toasts.fail("Could not load the retention settings", error),
    );
    void this.refreshStorage();
  }

  value(limit: Limit): number {
    return this.staged()[limit] ?? (this.policy() ?? DEFAULT_LIMITS)[limit];
  }

  stage(limit: Limit, value: number): void {
    this.staged.update((staged) => ({ ...staged, [limit]: value }));
  }

  /**
   * Throws the reasons when the limits are invalid, which the settings section shows. `emptyField` says that
   * a limit field is empty: the number field reports no value then, so the staged one is what was left
   * while the user deleted the text, and must not be saved.
   */
  async save(emptyField = false): Promise<void> {
    if (!this.loaded() || this.running()) return;
    const limit = (name: Limit) => (emptyField ? "" : String(this.value(name)));
    const { policy, problems } = parseRetention({
      maxAgeDays: limit("maxAgeDays"),
      maxMessages: limit("maxMessages"),
    });
    if (!policy) throw new Error(problems.join(" "));
    this.running.set(true);
    try {
      this.policy.set(toLimits(await this.ipc.retentionSet(policy)));
      this.staged.set({});
      this.toasts.info("Retention saved; older history was deleted.");
      await this.refreshStorage();
    } catch (error) {
      this.toasts.fail("Could not save the retention settings", error);
    } finally {
      this.running.set(false);
    }
  }

  async deleteHistory(): Promise<void> {
    const confirmed = await this.dialogs.confirm(
      "Delete all recorded messages and the tool call history? Servers, flows and other settings stay.",
      { confirmLabel: "Delete history", danger: true },
    );
    if (!confirmed) return;
    this.running.set(true);
    try {
      const deleted = await this.ipc.historyDeleteAll();
      this.toasts.info(deleted === 1 ? "Deleted 1 message." : `Deleted ${deleted} messages.`);
      await this.refreshStorage();
    } catch (error) {
      this.toasts.fail("Could not delete the history", error);
    } finally {
      this.running.set(false);
    }
  }

  private async refreshStorage(): Promise<void> {
    try {
      this.storage.set(await this.ipc.storageInfo());
    } catch (error) {
      this.toasts.fail("Could not read the database size", error);
    }
  }
}
