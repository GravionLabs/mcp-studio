import { ChangeDetectionStrategy, Component, computed, input } from "@angular/core";
import type { OutputCheck } from "../../core/bindings";
import { JsonView } from "../../ui/json-view/json-view";
import type { ParsedResult, ResultBlock } from "./result.model";
import { describeOutputCheck, prettyJson } from "./result.model";

/** Renders tool results and other MCP content: text, JSON, images, audio, resources, and links. */
@Component({
  selector: "app-result-view",
  imports: [JsonView],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./result-view.html",
  styleUrl: "./result-view.css",
})
export class ResultView {
  readonly result = input.required<ParsedResult>();
  /** The check against the `outputSchema` of the tool; only a fresh tool call has one. */
  readonly outputCheck = input<OutputCheck>({ status: "notChecked" });
  protected readonly check = computed(() => describeOutputCheck(this.outputCheck()));
  protected readonly hasStructured = computed(() => this.result().structured !== undefined);

  protected pretty(text: string): string {
    return prettyJson(text);
  }

  protected size(base64: string): string {
    const bytes = Math.floor((base64.length * 3) / 4);
    return bytes < 1024 ? `${bytes} B` : `${(bytes / 1024).toFixed(1)} KiB`;
  }

  protected trackBlock(index: number, block: ResultBlock): string {
    return `${index}:${block.kind}`;
  }
}
