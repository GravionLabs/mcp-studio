import type { ElementRef } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  afterNextRender,
  inject,
  viewChild,
} from "@angular/core";
import {
  HX_DIALOG_DATA,
  HxButton,
  HxDialogFooter,
  HxDialogRef,
  HxField,
  HxInput,
} from "@gravionlabs/helix-ui";

export interface PromptDialogData {
  /** The label of the field. */
  message: string;
  initial: string;
  confirmLabel: string;
}

/**
 * The content of a text prompt, opened by `DialogService` in a Helix dialog. It closes with the text as typed when
 * accepted, and without a result otherwise.
 */
@Component({
  selector: "app-prompt-dialog",
  imports: [HxButton, HxDialogFooter, HxField, HxInput],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./prompt-dialog.html",
})
export class PromptDialog {
  protected readonly data = inject(HX_DIALOG_DATA) as PromptDialogData;
  private readonly ref = inject<HxDialogRef<string>>(HxDialogRef);
  private readonly input = viewChild.required<ElementRef<HTMLInputElement>>("input");

  constructor() {
    // After the render in which the dialog places its own focus, so that the field keeps it.
    afterNextRender(() =>
      queueMicrotask(() => {
        const input = this.input().nativeElement;
        input.focus();
        input.select();
      }),
    );
  }

  protected accept(event?: Event): void {
    // Enter that ends the composition of an input method belongs to the text.
    if (event instanceof KeyboardEvent && event.isComposing) return;
    event?.preventDefault();
    this.ref.close(this.input().nativeElement.value);
  }

  protected cancel(): void {
    this.ref.close();
  }
}
