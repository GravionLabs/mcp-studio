import { ChangeDetectionStrategy, Component, inject } from "@angular/core";
import { HxStatusBar, HxStatusItem, HxStatusUpdate } from "@gravionlabs/helix-app";
import { ConnectionStatusService } from "../../core/connection-status.service";

@Component({
  selector: "app-status-bar",
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HxStatusBar, HxStatusItem, HxStatusUpdate],
  templateUrl: "./status-bar.html",
  styleUrl: "./status-bar.css",
})
export class StatusBar {
  protected readonly status = inject(ConnectionStatusService);
}
