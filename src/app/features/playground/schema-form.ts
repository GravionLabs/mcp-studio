import { NgTemplateOutlet } from "@angular/common";
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  input,
  linkedSignal,
  output,
  signal,
} from "@angular/core";
import {
  HxButton,
  HxCheckbox,
  HxField,
  HxFieldset,
  HxInput,
  HxSelect,
} from "@gravionlabs/helix-ui";
import type { FieldKind, JsonSchema } from "./schema-form.model";
import { defaultValue, formatValue, kindOf, parseNumber, resolve } from "./schema-form.model";

/**
 * Renders a form for a JSON Schema value. Recursive: objects and arrays render this component for
 * their children. Anything the form cannot express is edited as JSON text.
 */
@Component({
  selector: "app-schema-form",
  imports: [NgTemplateOutlet, HxButton, HxCheckbox, HxField, HxFieldset, HxInput, HxSelect],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./schema-form.html",
  styleUrl: "./schema-form.css",
})
export class SchemaForm {
  readonly schema = input.required<JsonSchema>();
  /** The schema of the whole tool input, for `$ref` resolution. */
  readonly root = input.required<JsonSchema>();
  readonly value = input<unknown>();
  readonly label = input("");
  readonly required = input(false);
  readonly valueChange = output<unknown>();

  protected readonly resolved = computed(() => resolve(this.schema(), this.root()));
  protected readonly kind = computed<FieldKind>(() => kindOf(this.schema(), this.root()));
  protected readonly properties = computed(() =>
    Object.entries(this.resolved().properties ?? {}).map(([name, schema]) => ({
      name,
      schema,
      required: (this.resolved().required ?? []).includes(name),
    })),
  );
  protected readonly items = computed(() =>
    Array.isArray(this.value()) ? (this.value() as unknown[]) : [],
  );
  protected readonly record = computed(() =>
    typeof this.value() === "object" && this.value() !== null && !Array.isArray(this.value())
      ? (this.value() as Record<string, unknown>)
      : {},
  );
  protected readonly jsonText = computed(() => {
    const value = this.value();
    return value === undefined ? "" : JSON.stringify(value, null, 2);
  });
  protected readonly jsonInvalid = signal(false);
  /** What the number field shows: the typed text for as long as it stands for the value. */
  protected readonly numberText = linkedSignal<unknown, string>({
    source: this.value,
    computation: (value, previous) =>
      previous && Object.is(parseNumber(previous.value), value)
        ? previous.value
        : formatValue(value),
  });
  protected readonly numberError = computed(() =>
    typeof parseNumber(this.numberText()) === "string"
      ? "Not a number that can be sent as typed. Use . as the decimal point."
      : null,
  );
  /** The options of an enum by position, so that each keeps the type of its value. */
  protected readonly enumChoices = computed(() => {
    const options = (this.resolved().enum ?? []).map((option, value) => ({
      label: formatValue(option),
      value,
    }));
    return this.required() ? options : [{ label: "—", value: -1 }, ...options];
  });
  protected readonly enumIndex = computed(() => {
    const current = JSON.stringify(this.value());
    return (this.resolved().enum ?? []).findIndex((o) => JSON.stringify(o) === current);
  });

  protected field(name: string, next: unknown): void {
    this.valueChange.emit({ ...this.record(), [name]: next });
  }

  protected item(index: number, next: unknown): void {
    this.valueChange.emit(this.items().map((v, i) => (i === index ? next : v)));
  }

  protected addItem(): void {
    const itemSchema = this.resolved().items;
    const initial = itemSchema ? defaultValue(itemSchema, this.root()) : undefined;
    this.valueChange.emit([
      ...this.items(),
      initial ?? (itemSchema && kindOf(itemSchema, this.root()) === "string" ? "" : undefined),
    ]);
  }

  protected removeItem(index: number): void {
    this.valueChange.emit(this.items().filter((_, i) => i !== index));
  }

  protected text(event: Event): string {
    return (event.target as HTMLInputElement | HTMLTextAreaElement).value;
  }

  protected checked(event: Event): boolean {
    return (event.target as HTMLInputElement).checked;
  }

  protected setNumber(event: Event): void {
    const raw = this.text(event);
    this.numberText.set(raw);
    this.valueChange.emit(parseNumber(raw));
  }

  protected selectEnum(index: unknown): void {
    this.valueChange.emit(
      typeof index === "number" ? (this.resolved().enum ?? [])[index] : undefined,
    );
  }

  protected setJson(event: Event): void {
    const raw = this.text(event);
    if (raw.trim() === "") {
      this.jsonInvalid.set(false);
      this.valueChange.emit(undefined);
      return;
    }
    try {
      this.valueChange.emit(JSON.parse(raw));
      this.jsonInvalid.set(false);
    } catch {
      this.jsonInvalid.set(true);
    }
  }

  protected title(): string {
    return this.label() || this.resolved().title || "";
  }

  /** A group has no required marker of its own, so its name carries it. */
  protected legend(): string {
    return this.required() ? `${this.title()} *` : this.title();
  }
}
