import { Injectable, computed, inject, signal } from "@angular/core";
import { describeError, IpcError } from "../../core/ipc-error";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";

/**
 * The address of the MCP Registry, shared by the settings page and the registry page. A typed address
 * is only staged; the core checks it when `save` stores it.
 */
@Injectable({ providedIn: "root" })
export class McpRegistrySettings {
  private readonly ipc = inject(TauriIpcService);
  private readonly toasts = inject(ToastService);

  private readonly stored = signal<string | null>(null);
  private readonly staged = signal<string | null>(null);
  private readonly running = signal(false);

  readonly busy = this.running.asReadonly();
  /** The registry that is asked; `null` until it is known. */
  readonly address = this.stored.asReadonly();
  /** What the field shows. */
  readonly value = computed(() => this.staged() ?? this.stored() ?? "");
  readonly dirty = computed(
    () => this.stored() !== null && this.staged() !== null && this.staged() !== this.stored(),
  );

  /** Reads the stored address. A staged one stays. */
  async load(): Promise<void> {
    try {
      this.stored.set(await this.ipc.mcpRegistryAddress());
    } catch (error) {
      this.toasts.fail("Could not load the registry address", error);
    }
  }

  stage(address: string): void {
    this.staged.set(address);
  }

  /** Throws why the address is not saved, which the settings section shows; it stays staged. */
  async save(): Promise<void> {
    if (this.stored() === null || this.running()) return;
    try {
      await this.store(this.value());
    } catch (error) {
      const detail = error instanceof IpcError ? error.detail : describeError(error);
      throw new Error(detail, { cause: error });
    }
  }

  /** Stores the official address again at once. */
  async reset(): Promise<void> {
    if (this.running()) return;
    try {
      await this.store("");
    } catch (error) {
      this.toasts.fail("Could not reset the registry address", error);
    }
  }

  private async store(address: string): Promise<void> {
    this.running.set(true);
    try {
      this.stored.set(await this.ipc.mcpRegistrySetAddress(address));
      this.staged.set(null);
    } finally {
      this.running.set(false);
    }
  }
}
