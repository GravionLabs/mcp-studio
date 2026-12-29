import { Component, signal } from "@angular/core";
import { TestBed, type ComponentFixture } from "@angular/core/testing";
import { FormsModule } from "@angular/forms";
import { HxField, HxInput, HxSelect } from "@gravionlabs/helix-ui";
import { describe, expect, it } from "vitest";
import { button, choose, field, settle, textOf, type } from "./screen";

@Component({
  imports: [FormsModule, HxField, HxInput, HxSelect],
  template: `
    <label>Nested name <input value="nested" /></label>
    <hx-field label="Connected name" required><input hx-input value="connected" /></hx-field>
    <textarea aria-label="Notes">aria</textarea>
    <hx-field label="Fruit">
      <hx-select [options]="fruits" [(ngModel)]="fruit" />
    </hx-field>
    <label>Nested fruit <hx-select [options]="fruits" [(ngModel)]="nestedFruit" /></label>
    <hx-select ariaLabel="Named fruit" [options]="fruits" [(ngModel)]="namedFruit" />
    <hx-select ariaLabel="Locked fruit" [options]="fruits" disabled />
    <button type="button" (click)="clicked.set('button')">Save</button>
    <a href="#" (click)="$event.preventDefault(); clicked.set('link')">Open docs</a>
  `,
})
class Host {
  readonly fruits = [
    { label: "Apple", value: "apple" },
    { label: "Banana", value: "banana" },
    { label: "Cherry", value: "cherry", disabled: true },
  ];
  readonly fruit = signal<string | null>(null);
  readonly nestedFruit = signal<string | null>(null);
  readonly namedFruit = signal<string | null>(null);
  readonly clicked = signal("");
}

async function render(): Promise<{ fixture: ComponentFixture<Host>; page: HTMLElement }> {
  const fixture = TestBed.createComponent(Host);
  await settle(fixture);
  return { fixture, page: fixture.nativeElement as HTMLElement };
}

describe("field", () => {
  it("finds an input nested in its label, connected by `for` and named by `aria-label`", async () => {
    const { page } = await render();

    expect(field(page, "Nested name").value).toBe("nested");
    expect(field(page, "Connected name").value).toBe("connected");
    expect(field(page, "Notes").value).toBe("aria");
    type(field(page, "Connected name"), "typed");
    expect(field(page, "Connected name").value).toBe("typed");
  });

  it("fails for a label that names no input", async () => {
    const { page } = await render();

    expect(() => field(page, "Missing")).toThrow('no field "Missing"');
    expect(() => field(page, "Fruit")).toThrow('no field "Fruit"');
  });
});

describe("button", () => {
  it("finds buttons and links", async () => {
    const { fixture, page } = await render();

    button(page, "Save").click();
    expect(fixture.componentInstance.clicked()).toBe("button");
    button(page, "Open docs").click();
    expect(fixture.componentInstance.clicked()).toBe("link");
    expect(() => button(page, "Delete")).toThrow('no button "Delete"');
  });
});

describe("choose", () => {
  it("chooses an option of a select in an hx-field, in a label and with an aria-label", async () => {
    const { fixture, page } = await render();
    const host = fixture.componentInstance;

    await choose(fixture, page, "Fruit", "Banana");
    await choose(fixture, page, "Nested fruit", "Apple");
    await choose(fixture, page, "Named fruit", "Banana");

    expect([host.fruit(), host.nestedFruit(), host.namedFruit()]).toEqual([
      "banana",
      "apple",
      "banana",
    ]);
    const shown = Array.from(page.querySelectorAll(".hx-select-label"), textOf);
    expect(shown.slice(0, 3)).toEqual(["Banana", "Apple", "Banana"]);

    await choose(fixture, page, "Fruit", "Apple");
    expect(host.fruit()).toBe("apple");
  });

  it("fails for an unknown select, an unknown option and what is disabled", async () => {
    const { fixture, page } = await render();

    await expect(choose(fixture, page, "Vegetable", "Apple")).rejects.toThrow(
      'no select "Vegetable"',
    );
    await expect(choose(fixture, page, "Locked fruit", "Apple")).rejects.toThrow("is disabled");
    await expect(choose(fixture, page, "Fruit", "Durian")).rejects.toThrow(
      'no option "Durian" among: Apple | Banana | Cherry',
    );
    await expect(choose(fixture, page, "Named fruit", "Cherry")).rejects.toThrow(
      'option "Cherry" is disabled',
    );
  });
});
