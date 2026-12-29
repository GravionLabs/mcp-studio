import { ChangeDetectionStrategy, Component, input } from "@angular/core";
import { HX_CODE_LANGUAGES, HxDiffView } from "@gravionlabs/helix-code";
import { JSON_ONLY } from "../json-editor/json-languages";

/**
 * `hx-diff-view` set up for JSON. Only `app-json-diff` uses it, in a `@defer` block, so that
 * CodeMirror stays out of the initial bundle.
 */
@Component({
  selector: "app-json-code-diff",
  imports: [HxDiffView],
  changeDetection: ChangeDetectionStrategy.OnPush,
  providers: [{ provide: HX_CODE_LANGUAGES, useValue: JSON_ONLY }],
  templateUrl: "./json-code-diff.html",
})
export class JsonCodeDiff {
  readonly original = input.required<string>();
  readonly modified = input.required<string>();
}
