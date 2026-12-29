import type { OnInit } from "@angular/core";
import { ChangeDetectionStrategy, Component, inject, signal } from "@angular/core";
import { HxButton, HxCheckbox, HxField, HxInput } from "@gravionlabs/helix-ui";
import { describeError, IpcError } from "../../core/ipc-error";
import { ToastService } from "../../core/toast.service";
import { KeyValueEditor } from "../../ui/key-value-editor/key-value-editor";
import type { KeyValueRow } from "../../ui/key-value-editor/key-value-row";
import { TraceExportSettings } from "./trace-export-settings";
import type { SaveErrorField } from "./trace-export.model";
import { saveErrorField } from "./trace-export.model";

/**
 * Optional export of spans to an OpenTelemetry collector (OTLP over HTTP), as a block of the traces page. Off
 * by default. The settings page edits the same state.
 */
@Component({
  selector: "app-trace-export",
  imports: [HxButton, HxCheckbox, HxField, HxInput, KeyValueEditor],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./trace-export.html",
  styleUrl: "./trace-export.css",
})
export class TraceExport implements OnInit {
  private readonly toasts = inject(ToastService);
  protected readonly settings = inject(TraceExportSettings);

  /** What the backend refused at the last save, for the field it is about. */
  private readonly refused = signal<{ field: SaveErrorField; message: string } | null>(null);

  ngOnInit(): void {
    void this.settings.load();
  }

  protected text(event: Event): string {
    return (event.target as HTMLInputElement).value;
  }

  protected errorAt(field: SaveErrorField): string | null {
    const refused = this.refused();
    return refused?.field === field ? refused.message : null;
  }

  protected setEndpoint(endpoint: string): void {
    this.clearError("endpoint");
    this.settings.setEndpoint(endpoint);
  }

  protected setRows(rows: KeyValueRow[]): void {
    this.clearError("headers");
    this.settings.setRows(rows);
  }

  protected async save(): Promise<void> {
    this.refused.set(null);
    try {
      await this.settings.save();
    } catch (error) {
      const cause = error instanceof Error ? error.cause : error;
      const message = cause instanceof IpcError ? cause.detail : describeError(cause);
      const field = saveErrorField(message);
      if (field) this.refused.set({ field, message });
      else this.toasts.fail("Could not save the export settings", error);
    }
  }

  private clearError(field: SaveErrorField): void {
    if (this.refused()?.field === field) this.refused.set(null);
  }
}
