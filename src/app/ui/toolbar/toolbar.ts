import { ChangeDetectionStrategy, Component, inject } from "@angular/core";
import { ThemeService } from "../../core/theme.service";
import { EnvironmentsStore } from "../../features/environments/environments.store";
import { PaneLayoutService } from "../pane-layout.service";

@Component({
  selector: "app-toolbar",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./toolbar.html",
  styleUrl: "./toolbar.css",
})
export class Toolbar {
  protected readonly theme = inject(ThemeService);
  protected readonly layout = inject(PaneLayoutService);
  protected readonly environments = inject(EnvironmentsStore);

  protected select(event: Event): void {
    this.environments.setActive((event.target as HTMLSelectElement).value || null);
  }
}
