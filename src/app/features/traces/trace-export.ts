import type { OnInit } from "@angular/core";
import { ChangeDetectionStrategy, Component, inject } from "@angular/core";
import { ToastService } from "../../core/toast.service";
import { KeyValueEditor } from "../../ui/key-value-editor/key-value-editor";
import { TraceExportSettings } from "./trace-export-settings";

/**
 * Optional export of spans to an OpenTelemetry collector (OTLP over HTTP), as a block of the traces page. Off
 * by default. The settings page edits the same state.
 */
@Component({
  selector: "app-trace-export",
  imports: [KeyValueEditor],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./trace-export.html",
  styleUrl: "./trace-export.css",
})
export class TraceExport implements OnInit {
  private readonly toasts = inject(ToastService);
  protected readonly settings = inject(TraceExportSettings);

  ngOnInit(): void {
    void this.settings.load();
  }

  protected text(event: Event): string {
    return (event.target as HTMLInputElement).value;
  }

  protected async save(): Promise<void> {
    try {
      await this.settings.save();
    } catch (error) {
      this.toasts.fail("Could not save the export settings", error);
    }
  }
}
