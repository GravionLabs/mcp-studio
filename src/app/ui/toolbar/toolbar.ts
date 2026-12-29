import { ChangeDetectionStrategy, Component, computed, inject } from "@angular/core";
import { HxButton, HxSelect } from "@gravionlabs/helix-ui";
import { ThemeService } from "../../core/theme.service";
import { EnvironmentsStore } from "../../features/environments/environments.store";
import { PaneLayoutService } from "../pane-layout.service";

@Component({
  selector: "app-toolbar",
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HxButton, HxSelect],
  templateUrl: "./toolbar.html",
  styleUrl: "./toolbar.css",
})
export class Toolbar {
  protected readonly theme = inject(ThemeService);
  protected readonly layout = inject(PaneLayoutService);
  protected readonly environments = inject(EnvironmentsStore);

  /** The environments after the entry `None`, whose empty id stands for no active environment. */
  protected readonly options = computed(() => [
    { id: "", name: "None" },
    ...this.environments.environments(),
  ]);

  protected select(id: unknown): void {
    this.environments.setActive(typeof id === "string" && id !== "" ? id : null);
  }
}
