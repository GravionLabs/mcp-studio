import { ChangeDetectionStrategy, Component, computed, input } from "@angular/core";

/** Pretty-printed, read-only JSON. */
@Component({
  selector: "app-json-view",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./json-view.html",
  styles: `
    .json {
      margin: 0;
      padding: var(--h-space-2);
      overflow: auto;
      max-height: var(--json-max-height, 320px);
      background: var(--h-content-background);
      border: 1px solid var(--h-content-border-color);
      border-radius: var(--h-content-border-radius);
      white-space: pre-wrap;
      word-break: break-word;
    }
  `,
})
export class JsonView {
  readonly value = input<unknown>();
  protected readonly text = computed(() => {
    const value = this.value();
    if (value === undefined) return "";
    if (typeof value === "string") {
      try {
        return JSON.stringify(JSON.parse(value), null, 2);
      } catch {
        return value;
      }
    }
    return JSON.stringify(value, null, 2);
  });
}
