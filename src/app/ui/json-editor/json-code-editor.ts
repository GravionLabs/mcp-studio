import {
  ChangeDetectionStrategy,
  Component,
  effect,
  inject,
  input,
  linkedSignal,
  output,
  untracked,
  viewChild,
} from "@angular/core";
import { jsonParseLinter } from "@codemirror/lang-json";
import { linter, lintGutter } from "@codemirror/lint";
import { Prec, type Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { HxShortcutRegistry } from "@gravionlabs/helix-app";
import { HX_CODE_LANGUAGES, HxCodeEditor } from "@gravionlabs/helix-code";
import { allowsShortcut } from "../../core/shortcuts";
import { JSON_ONLY } from "./json-languages";

const EXTENSIONS: readonly Extension[] = [
  linter(jsonParseLinter()),
  lintGutter(),
  EditorView.theme({
    ".cm-scroller": { maxHeight: "var(--json-max-height, 320px)", overflow: "auto" },
  }),
];

/**
 * Lets the app shortcuts with Ctrl or Cmd win over the keys of the editor, which binds `Mod-Enter`
 * to a blank line and marks the event as handled. Without Ctrl or Cmd the key is typed text.
 */
function appShortcuts(shortcuts: HxShortcutRegistry): Extension {
  return Prec.highest(
    EditorView.domEventHandlers({
      keydown: (event) => {
        if (!(event.ctrlKey || event.metaKey) || !allowsShortcut(event, document)) return false;
        // A held key is swallowed, so that it does not call the tool again and again.
        if (event.repeat) return shortcuts.commandFor(event) !== undefined;
        return shortcuts.handle(event);
      },
    }),
  );
}

/**
 * `hx-code-editor` set up for JSON. Only `app-json-editor` uses it, in a `@defer` block, so that
 * CodeMirror stays out of the initial bundle.
 */
@Component({
  selector: "app-json-code-editor",
  imports: [HxCodeEditor],
  changeDetection: ChangeDetectionStrategy.OnPush,
  providers: [{ provide: HX_CODE_LANGUAGES, useValue: JSON_ONLY }],
  templateUrl: "./json-code-editor.html",
})
export class JsonCodeEditor {
  readonly value = input.required<string>();
  readonly label = input<string | null>(null);
  readonly labelledby = input<string | null>(null);
  readonly valueChange = output<string>();

  protected readonly extensions: readonly Extension[] = [
    ...EXTENSIONS,
    appShortcuts(inject(HxShortcutRegistry)),
  ];
  private readonly editor = viewChild(HxCodeEditor);
  private refocus = false;

  /** The text the editor starts with. It stays while `value` only repeats what the editor shows. */
  protected readonly seed = linkedSignal<string, { id: number; text: string }>({
    source: this.value,
    computation: (text, previous) => {
      if (!previous) return { id: 0, text };
      // Only `value` decides when to look again, not the editor being created.
      const view = untracked(() => this.editor()?.view());
      if (view?.state.doc.toString() === text) return previous.value;
      this.refocus ||= view?.hasFocus ?? false;
      return { id: previous.value.id + 1, text };
    },
  });

  constructor() {
    effect(() => {
      const view = this.editor()?.view();
      if (view && this.refocus) {
        this.refocus = false;
        view.focus();
      }
    });
  }
}
