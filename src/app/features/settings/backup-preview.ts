import { ChangeDetectionStrategy, Component, inject } from "@angular/core";
import { HxButton, HxMessage } from "@gravionlabs/helix-ui";
import { BackupSettings } from "./backup-settings";
import {
  describeSecret,
  describeTable,
  hasChanges,
  moreNames,
  tablesWithRows,
} from "./settings.model";

/**
 * The custom item of the Backup page: what the chosen file would change, and after the import the secrets
 * that still have to be entered. Empty when neither applies.
 */
@Component({
  selector: "app-backup-preview",
  imports: [HxButton, HxMessage],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./backup-preview.html",
  styleUrl: "./backup-preview.css",
})
export class BackupPreview {
  protected readonly backup = inject(BackupSettings);
  protected readonly describeTable = describeTable;
  protected readonly describeSecret = describeSecret;
  protected readonly moreNames = moreNames;
  protected readonly tablesWithRows = tablesWithRows;
  protected readonly hasChanges = hasChanges;
}
