import { Injectable, computed, inject, signal } from "@angular/core";
import type { ExportConfig, ExportStatus } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import type { KeyValueRow } from "../../ui/key-value-editor/key-value-row";
import type { SecretWrite } from "../../ui/key-value-editor/key-value-rows";
import { recordToRows, rowsToRecord } from "../../ui/key-value-editor/key-value-rows";
import { describeExport } from "./trace-export.model";

const NO_STATUS: ExportStatus = {
  lastAttemptAt: null,
  lastSuccessAt: null,
  lastError: null,
  exported: 0,
};

/** The export settings as the form shows them. */
interface ExportForm {
  enabled: boolean;
  endpoint: string;
  rows: KeyValueRow[];
}

function toForm(config: ExportConfig): ExportForm {
  return {
    enabled: config.enabled ?? false,
    endpoint: config.endpoint ?? "",
    rows: recordToRows(config.headers ?? {}),
  };
}

function sameRows(a: KeyValueRow[], b: KeyValueRow[]): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

/**
 * The state behind the OpenTelemetry export, shared by the settings page and the traces page. A change is
 * only staged; `save` writes the new secret values to the keyring, then the config that refers to them.
 */
@Injectable({ providedIn: "root" })
export class TraceExportSettings {
  private readonly ipc = inject(TauriIpcService);
  private readonly toasts = inject(ToastService);

  private readonly stored = signal<ExportForm | null>(null);
  private readonly staged = signal<Partial<ExportForm>>({});
  private readonly lastStatus = signal<ExportStatus>(NO_STATUS);
  private readonly running = signal(false);

  readonly busy = this.running.asReadonly();
  readonly status = this.lastStatus.asReadonly();
  /** False until the stored config is known: nothing may be saved over an unknown one. */
  readonly loaded = computed(() => this.stored() !== null);
  readonly enabled = computed(() => this.value("enabled"));
  readonly endpoint = computed(() => this.value("endpoint"));
  readonly rows = computed(() => this.value("rows"));
  /** Whether the export is on as stored, which is what the status and "Export now" are about. */
  readonly exporting = computed(() => this.stored()?.enabled ?? false);
  readonly summary = computed(() => describeExport(this.exporting(), this.lastStatus()));
  readonly dirty = computed(() => {
    const stored = this.stored();
    if (!stored) return false;
    const { enabled, endpoint, rows } = this.staged();
    return (
      (enabled !== undefined && enabled !== stored.enabled) ||
      (endpoint !== undefined && endpoint !== stored.endpoint) ||
      (rows !== undefined && !sameRows(rows, stored.rows))
    );
  });

  /** Reads the stored config and the status. Staged values stay, so a second view does not drop them. */
  async load(): Promise<void> {
    try {
      const [config, status] = await Promise.all([
        this.ipc.traceExportConfig(),
        this.ipc.traceExportStatus(),
      ]);
      this.stored.set(toForm(config));
      this.lastStatus.set(status);
    } catch (error) {
      this.toasts.fail("Could not load the export settings", error);
    }
  }

  setEnabled(enabled: boolean): void {
    this.staged.update((staged) => ({ ...staged, enabled }));
  }

  setEndpoint(endpoint: string): void {
    this.staged.update((staged) => ({ ...staged, endpoint }));
  }

  setRows(rows: KeyValueRow[]): void {
    this.staged.update((staged) => ({ ...staged, rows }));
  }

  /**
   * Writes the new secret values, then the config, which then replaces the staged values. Throws when that
   * fails and keeps the staged values, so the user can retry.
   */
  async save(): Promise<void> {
    if (!this.loaded() || this.running()) return;
    this.running.set(true);
    const writes: SecretWrite[] = [];
    const headers = rowsToRecord(this.rows(), () => crypto.randomUUID(), writes);
    try {
      for (const write of writes) await this.ipc.secretSet(write.name, write.value);
      const saved = await this.ipc.traceExportSetConfig({
        enabled: this.enabled(),
        endpoint: this.endpoint(),
        headers,
      });
      this.stored.set(toForm(saved));
      this.staged.set({});
      this.toasts.success(saved.enabled === true ? "Export is on" : "Export is off");
    } catch (error) {
      const detail = error instanceof Error ? error.message : String(error);
      throw new Error(`Could not save the export settings: ${detail}`, { cause: error });
    } finally {
      this.running.set(false);
    }
    await this.refreshStatus();
  }

  async exportNow(): Promise<void> {
    this.running.set(true);
    try {
      this.lastStatus.set(await this.ipc.traceExportNow());
    } catch (error) {
      this.toasts.fail("Could not export", error);
    } finally {
      this.running.set(false);
    }
  }

  private value<K extends keyof ExportForm>(name: K): ExportForm[K] {
    return this.staged()[name] ?? (this.stored() ?? toForm({}))[name];
  }

  private async refreshStatus(): Promise<void> {
    try {
      this.lastStatus.set(await this.ipc.traceExportStatus());
    } catch (error) {
      this.toasts.fail("Could not read the export status", error);
    }
  }
}
