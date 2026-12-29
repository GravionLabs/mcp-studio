import { ChangeDetectionStrategy, Component, inject } from "@angular/core";
import { HxStatusBar, HxStatusItem } from "@gravionlabs/helix-app";
import { ConnectionStatusService } from "../../core/connection-status.service";
import { UpdateService } from "../../core/update.service";

@Component({
  selector: "app-status-bar",
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HxStatusBar, HxStatusItem],
  templateUrl: "./status-bar.html",
  styleUrl: "./status-bar.css",
})
export class StatusBar {
  protected readonly status = inject(ConnectionStatusService);
  protected readonly updates = inject(UpdateService);
}
