import type { ElementRef } from "@angular/core";
import { ChangeDetectionStrategy, Component, input, output, viewChild } from "@angular/core";
import { HxButton, HxCheckbox, HxInput } from "@gravionlabs/helix-ui";

import type { KeyValueRow } from "./key-value-row";

/** Editable list of name/value pairs (environment variables, headers). */
@Component({
  selector: "app-key-value-editor",
  imports: [HxButton, HxCheckbox, HxInput],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./key-value-editor.html",
  styleUrl: "./key-value-editor.css",
})
export class KeyValueEditor {
  readonly rows = input.required<KeyValueRow[]>();
  readonly keyPlaceholder = input("NAME");
  readonly valuePlaceholder = input("value");
  /** New rows start as secrets (used for headers such as Authorization). */
  readonly secretsDefault = input(false);
  readonly rowsChange = output<KeyValueRow[]>();
  private readonly addButton = viewChild.required<ElementRef<HTMLButtonElement>>("addButton");

  protected edit(index: number, patch: Partial<KeyValueRow>): void {
    this.rowsChange.emit(this.rows().map((row, i) => (i === index ? { ...row, ...patch } : row)));
  }

  protected add(): void {
    this.rowsChange.emit([...this.rows(), { key: "", value: "", secret: this.secretsDefault() }]);
  }

  /** What tells a row apart in the accessible names; a name may be empty or used twice. */
  protected rowName(index: number, key: string): string {
    const name = key.trim();
    return name === "" ? `row ${index + 1}` : `row ${index + 1} (${name})`;
  }

  protected remove(index: number): void {
    // Rows are tracked by position: only the button of the last row goes away, and the focus with it.
    if (index === this.rows().length - 1) this.addButton().nativeElement.focus();
    this.rowsChange.emit(this.rows().filter((_, i) => i !== index));
  }

  protected checked(event: Event): boolean {
    return (event.target as HTMLInputElement).checked;
  }

  protected text(event: Event): string {
    return (event.target as HTMLInputElement).value;
  }
}
