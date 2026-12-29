import { ChangeDetectionStrategy, Component, computed, input } from "@angular/core";
import { JsonCodeDiff } from "./json-code-diff";
import type { DiffEntry } from "./json-diff";
import { diffJson, diffText, summarizeDiff } from "./json-diff";

/** The differences between two JSON documents: a summary and both texts with the changes marked. */
@Component({
  selector: "app-json-diff",
  imports: [JsonCodeDiff],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./json-diff-view.html",
  styleUrl: "./json-diff-view.css",
})
export class JsonDiffView {
  readonly before = input.required<unknown>();
  readonly after = input.required<unknown>();
  readonly ignoreTopLevel = input<string[]>([]);

  private readonly options = computed(() => ({ ignoreTopLevel: this.ignoreTopLevel() }));
  protected readonly entries = computed<DiffEntry[]>(() =>
    diffJson(this.before(), this.after(), this.options()),
  );
  protected readonly summary = computed(() => summarizeDiff(this.entries()));
  protected readonly original = computed(() => diffText(this.before(), this.options()));
  protected readonly modified = computed(() => diffText(this.after(), this.options()));
}
