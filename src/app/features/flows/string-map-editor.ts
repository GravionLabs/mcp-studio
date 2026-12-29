import type { ElementRef } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  output,
  viewChild,
} from "@angular/core";
import { HxButton, HxField, HxInput } from "@gravionlabs/helix-ui";

/** Edits a list of name/text pairs, keeping the order. Used for values, outputs, and the like. */
@Component({
  selector: "app-string-map-editor",
  imports: [HxButton, HxField, HxInput],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./string-map-editor.html",
  styles: `
    .row {
      display: flex;
      gap: var(--h-space-1);
      margin-bottom: var(--h-space-1);
    }

    .wide {
      flex: 1;
      min-width: 0;
    }
  `,
})
export class StringMapEditor {
  readonly value = input.required<Record<string, string>>();
  readonly keyLabel = input("entry");
  readonly valuePlaceholder = input("{{ steps.id.field }}");
  readonly valueChange = output<Record<string, string>>();
  private readonly addButton = viewChild.required<ElementRef<HTMLButtonElement>>("addButton");

  protected readonly rows = computed(() =>
    Object.entries(this.value()).map(([key, value], index) => ({ key, value, index })),
  );

  protected text(event: Event): string {
    return (event.target as HTMLInputElement).value;
  }

  protected rename(from: string, to: string): void {
    const next = to.trim();
    if (next === "" || next === from || next in this.value()) return;
    this.valueChange.emit(
      Object.fromEntries(Object.entries(this.value()).map(([k, v]) => [k === from ? next : k, v])),
    );
  }

  protected setValue(key: string, text: string): void {
    this.valueChange.emit({ ...this.value(), [key]: text });
  }

  protected remove(key: string): void {
    // Rows are tracked by position: only the button of the last row goes away, and the focus with it.
    if (this.rows().at(-1)?.key === key) this.addButton().nativeElement.focus();
    this.valueChange.emit(
      Object.fromEntries(Object.entries(this.value()).filter(([k]) => k !== key)),
    );
  }

  protected add(): void {
    let n = Object.keys(this.value()).length + 1;
    while (`${this.keyLabel()}${n}` in this.value()) n += 1;
    this.valueChange.emit({ ...this.value(), [`${this.keyLabel()}${n}`]: "" });
  }
}
