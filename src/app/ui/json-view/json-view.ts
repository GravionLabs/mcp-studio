import { ChangeDetectionStrategy, Component, computed, input } from "@angular/core";

/** Pretty-printed, read-only JSON. */
@Component({
  selector: "app-json-view",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./json-view.html",
  styleUrl: "./json-view.css",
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
