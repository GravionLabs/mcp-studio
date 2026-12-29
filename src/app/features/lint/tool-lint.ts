import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  input,
  signal,
} from "@angular/core";
import { HxButton, HxTag } from "@gravionlabs/helix-ui";
import type { LintReport } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ExplorerStore } from "../explorer/explorer.store";
import { ruleTitle, sections, summarize, tagSeverity } from "./lint.model";

/**
 * How good the tool definitions of a connected server are for a model that has to choose among them,
 * whether they hold text that may steer the model or hide from a person, whether the hints of a tool
 * fit its name, which results its history shows to lack a declared schema, and which names another
 * server uses too.
 */
@Component({
  selector: "app-tool-lint",
  imports: [HxButton, HxTag],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./tool-lint.html",
  styleUrl: "./tool-lint.css",
})
export class ToolLint {
  readonly serverId = input.required<string>();

  private readonly ipc = inject(TauriIpcService);
  private readonly explorer = inject(ExplorerStore);

  protected readonly report = signal<LintReport | null>(null);
  protected readonly sections = computed(() => {
    const report = this.report();
    return report ? sections(report) : [];
  });
  protected readonly summary = computed(() => {
    const report = this.report();
    return report ? summarize(report) : "";
  });
  protected readonly open = signal(false);
  protected ruleTitle = ruleTitle;
  protected tagSeverity = tagSeverity;

  constructor() {
    effect((onCleanup) => {
      const serverId = this.serverId();
      const tools = this.explorer.snapshot(serverId).tools;
      // The answer of an earlier run may arrive after the one of a later run.
      let stale = false;
      onCleanup(() => (stale = true));
      this.ipc.toolsLint(serverId, tools).then(
        (report) => !stale && this.report.set(report),
        () => !stale && this.report.set(null),
      );
    });
  }
}
