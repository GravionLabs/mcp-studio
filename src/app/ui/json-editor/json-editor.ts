import { ChangeDetectionStrategy, Component, input, output } from "@angular/core";
import { JsonCodeEditor } from "./json-code-editor";

/** JSON text editor with syntax checking. Schema problems are shown by the parent. */
@Component({
  selector: "app-json-editor",
  imports: [JsonCodeEditor],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./json-editor.html",
  // The name belongs to the text box inside, not to this element.
  host: { "[attr.aria-label]": "null", "[attr.aria-labelledby]": "null" },
  styles: `
    :host {
      display: block;
      min-width: 0;
    }
  `,
})
export class JsonEditor {
  readonly value = input.required<string>();
  readonly ariaLabel = input<string | null>(null, { alias: "aria-label" });
  readonly ariaLabelledby = input<string | null>(null, { alias: "aria-labelledby" });
  readonly valueChange = output<string>();
}
