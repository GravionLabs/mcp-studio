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
  styleUrl: "./json-editor.css",
})
export class JsonEditor {
  readonly value = input.required<string>();
  readonly ariaLabel = input<string | null>(null, { alias: "aria-label" });
  readonly ariaLabelledby = input<string | null>(null, { alias: "aria-labelledby" });
  /** Id of a command whose shortcut the editor leaves alone, also while it cannot run. */
  readonly reserved = input<string | null>(null);
  readonly valueChange = output<string>();
}
