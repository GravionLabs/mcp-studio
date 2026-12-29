import {
  ChangeDetectionStrategy,
  Component,
  effect,
  inject,
  input,
  signal,
  untracked,
} from "@angular/core";
import { HxButton } from "@gravionlabs/helix-ui";
import type { MockEntry, MockPayloads } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { describeError } from "../../core/ipc-error";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { MockEntryEditor } from "./mock-entry-editor";
import { describeEntry, isChanged } from "./mocks.model";
import { MocksStore } from "./mocks.store";

/** The entry that is edited: what is stored and what the user made of it. */
interface OpenEntry {
  position: number;
  stored: MockPayloads;
  draft: MockPayloads;
}

/** The recorded entries of a mock. The payloads of an entry are read when it is opened. */
@Component({
  imports: [HxButton, MockEntryEditor],
  selector: "app-mock-entries",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./mock-entries.html",
  styleUrl: "./mock-entries.css",
})
export class MockEntries {
  readonly mockId = input.required<string>();

  private readonly ipc = inject(TauriIpcService);
  private readonly store = inject(MocksStore);
  private readonly dialogs = inject(DialogService);
  private readonly toasts = inject(ToastService);

  /** Null until they were loaded. */
  protected readonly entries = signal<MockEntry[] | null>(null);
  protected readonly problem = signal("");
  protected readonly opened = signal<OpenEntry | null>(null);
  /** Why the open entry was not saved. */
  protected readonly refusal = signal("");
  /** An entry is read, saved or deleted; nothing else can be started meanwhile. */
  protected readonly busy = signal(false);
  protected readonly describe = describeEntry;

  constructor() {
    effect(() => {
      // The page is reused when the route changes to another mock.
      const id = this.mockId();
      untracked(() => {
        this.entries.set(null);
        this.close();
        void this.load(id);
      });
    });
  }

  protected async toggle({ position }: MockEntry): Promise<void> {
    const wasOpen = this.opened()?.position === position;
    if (!(await this.mayDiscard())) return;
    this.close();
    if (wasOpen) return;
    await this.run("Could not read the entry", async (id) => {
      const stored = await this.ipc.mockEntryRead(id, position);
      if (id === this.mockId()) this.opened.set({ position, stored, draft: stored });
    });
  }

  protected edit(change: Partial<MockPayloads>): void {
    this.opened.update((open) => open && { ...open, draft: { ...open.draft, ...change } });
  }

  protected async save(): Promise<void> {
    const open = this.opened();
    if (!open || this.busy()) return;
    const id = this.mockId();
    this.refusal.set("");
    this.busy.set(true);
    try {
      await this.ipc.mockEntrySave(id, open.position, open.draft);
      this.toasts.success("Entry saved");
      if (id === this.mockId()) this.close();
      await this.reload(id);
    } catch (error) {
      if (id === this.mockId()) this.refusal.set(describeError(error));
    } finally {
      this.busy.set(false);
    }
  }

  protected close(): void {
    this.opened.set(null);
    this.refusal.set("");
  }

  protected async remove(entry: MockEntry): Promise<void> {
    const confirmed = await this.dialogs.confirm(
      `Delete the recorded ${describeEntry(entry)}? This cannot be undone.`,
      { confirmLabel: "Delete", danger: true },
    );
    if (!confirmed) return;
    await this.run("Could not delete the entry", async (id) => {
      await this.ipc.mockEntryRemove(id, entry.position);
      if (id === this.mockId() && this.opened()?.position === entry.position) this.close();
      await this.reload(id);
    });
  }

  private async mayDiscard(): Promise<boolean> {
    const open = this.opened();
    if (!open || !isChanged(open.stored, open.draft)) return true;
    return this.dialogs.confirm("Discard the changes to the open entry?", {
      confirmLabel: "Discard",
      danger: true,
    });
  }

  private async run(failure: string, action: (mockId: string) => Promise<void>): Promise<void> {
    if (this.busy()) return;
    this.busy.set(true);
    try {
      await action(this.mockId());
    } catch (error) {
      this.toasts.fail(failure, error);
    } finally {
      this.busy.set(false);
    }
  }

  /** Lists the entries again, and the mocks, which show their number and the handshakes. */
  private async reload(id: string): Promise<void> {
    await Promise.all([this.load(id), this.store.load().catch(() => undefined)]);
  }

  private async load(id: string): Promise<void> {
    try {
      const entries = await this.ipc.mockEntries(id);
      if (id !== this.mockId()) return;
      this.entries.set(entries);
      this.problem.set("");
    } catch (error) {
      if (id === this.mockId()) this.problem.set(describeError(error));
    }
  }
}
