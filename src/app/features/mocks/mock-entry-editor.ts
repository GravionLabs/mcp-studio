import { ChangeDetectionStrategy, Component, input, output } from "@angular/core";
import { HxButton } from "@gravionlabs/helix-ui";
import type { MockPayloads } from "../../core/bindings";
import { JsonEditor } from "../../ui/json-editor/json-editor";

/** Request and response of a recorded entry as JSON. The parent keeps the texts and saves them. */
@Component({
  imports: [HxButton, JsonEditor],
  selector: "app-mock-entry-editor",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./mock-entry-editor.html",
  styleUrl: "./mock-entry-editor.css",
})
export class MockEntryEditor {
  readonly payloads = input.required<MockPayloads>();
  readonly saving = input(false);
  /** Why the entry was not saved. */
  readonly problem = input("");
  readonly changed = output<Partial<MockPayloads>>();
  readonly saved = output();
  readonly cancelled = output();
}
