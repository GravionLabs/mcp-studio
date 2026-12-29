import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { button, choose, errorOf, field, settle, textOf, type } from "../../../testing/screen";
import { SchemaForm } from "./schema-form";
import type { JsonSchema } from "./schema-form.model";

/** The form as its parents have it: every value it gives out is given back to it. */
async function render(schema: JsonSchema, initial?: unknown) {
  // The form nests itself; compiled just in time it does not know itself.
  TestBed.overrideComponent(SchemaForm, { add: { imports: [SchemaForm] } });
  const fixture = TestBed.createComponent(SchemaForm);
  const given: unknown[] = [];
  fixture.componentRef.setInput("schema", schema);
  fixture.componentRef.setInput("root", schema);
  fixture.componentRef.setInput("value", initial);
  fixture.componentInstance.valueChange.subscribe((value) => {
    given.push(value);
    fixture.componentRef.setInput("value", value);
  });
  const page = fixture.nativeElement as HTMLElement;
  await settle(fixture);
  const enter = async (label: string, text: string) => {
    type(field(page, label), text);
    await settle(fixture);
  };
  const press = async (label: string) => {
    button(page, label).click();
    await settle(fixture);
  };
  return { fixture, page, given, last: () => given.at(-1), enter, press };
}

function object(
  properties: Record<string, JsonSchema>,
  required: string[] = [],
): JsonSchema & { type: "object" } {
  return { type: "object", properties, required };
}

describe("SchemaForm", () => {
  it("has a field for every type, with required marks and descriptions as hints", async () => {
    const { page, given } = await render(
      object(
        {
          city: { type: "string", description: "Where to look" },
          ratio: { type: "number" },
          days: { type: "integer" },
          metric: { type: "boolean" },
          unit: { enum: ["c", "f"] },
          place: object({ street: { type: "string" } }),
          tags: { type: "array", items: { type: "string" } },
          extra: {},
        },
        ["city", "place"],
      ),
      {},
    );

    expect(field(page, "city").type).toBe("text");
    expect(field(page, "ratio").getAttribute("inputmode")).toBe("decimal");
    expect(field(page, "days").getAttribute("inputmode")).toBe("decimal");
    expect(field(page, "metric").type).toBe("checkbox");
    expect(field(page, "extra (JSON)").tagName).toBe("TEXTAREA");
    expect(page.querySelector("hx-select")).not.toBeNull();
    expect(Array.from(page.querySelectorAll("legend"), textOf)).toEqual(["place *", "tags"]);
    expect(field(page, "street").value).toBe("");
    expect(field(page, "city").getAttribute("aria-required")).toBe("true");
    expect(field(page, "ratio").hasAttribute("aria-required")).toBe(false);
    const hint = field(page, "city").getAttribute("aria-describedby")!;
    expect(textOf(page.querySelector(`[id="${hint}"]`)!)).toBe("Where to look");
    // Showing a value changes nothing.
    expect(given).toEqual([]);
  });

  it("gives out text, booleans and nested values", async () => {
    const { page, last, enter, press, fixture } = await render(
      object({
        metric: { type: "boolean" },
        place: object({ street: { type: "string" } }),
        stops: { type: "array", items: object({ km: { type: "number" } }) },
      }),
      {},
    );

    field(page, "metric").click();
    await settle(fixture);
    await enter("street", "Main");
    await press("+ Add item");
    await press("+ Add item");
    await enter("km", "2.5");

    expect(last()).toEqual({ metric: true, place: { street: "Main" }, stops: [{ km: 2.5 }, {}] });

    page.querySelector<HTMLButtonElement>('[aria-label="Remove item"]')!.click();
    await settle(fixture);
    expect(last()).toEqual({ metric: true, place: { street: "Main" }, stops: [{}] });
    expect(field(page, "km").value).toBe("");
  });

  it("keeps a number as typed while it is typed, and sends no value for an empty field", async () => {
    const { page, last, enter } = await render(object({ n: { type: "number" } }), {});

    for (const [typed, sent] of [
      ["1", 1],
      ["1.", 1],
      ["1.0", 1],
      ["1.05", 1.05],
      ["-", "-"],
      ["-3", -3],
      ["1e", "1e"],
      ["1e3", 1000],
      ["", undefined],
    ] as const) {
      await enter("n", typed);
      expect(field(page, "n").value).toBe(typed);
      expect(last()).toEqual({ n: sent });
    }
  });

  it("says when a number cannot be sent as typed", async () => {
    const { page, last, enter } = await render(object({ n: { type: "integer" } }), {});

    await enter("n", "1,000");
    expect(last()).toEqual({ n: "1,000" });
    expect(errorOf(page, "n")).toContain("Use . as the decimal point");

    await enter("n", "1000");
    expect(last()).toEqual({ n: 1000 });
    expect(errorOf(page, "n")).toBe("");
  });

  it("shows a number that was set from outside", async () => {
    const { fixture, page, enter, given } = await render({ type: "number", title: "n" });
    await enter("n", "1.50");

    fixture.componentRef.setInput("value", 2000000.5);
    await settle(fixture);

    expect(field(page, "n").value).toBe("2000000.5");
    expect(given).toEqual([1.5]);
  });

  it("keeps the type of an enum value and clears an optional one", async () => {
    const { fixture, page, last } = await render(object({ level: { enum: [1, "1", true] } }), {});

    await choose(fixture, page, "level", "1");
    expect(last()).toEqual({ level: 1 });
    await choose(fixture, page, "level", "true");
    expect(last()).toEqual({ level: true });
    await choose(fixture, page, "level", "—");
    expect(last()).toEqual({ level: undefined });
  });

  it("offers no empty choice for a required enum", async () => {
    const { fixture, page } = await render(object({ level: { enum: [1, 2] } }, ["level"]), {});

    await expect(choose(fixture, page, "level", "—")).rejects.toThrow('no option "—"');
  });

  it("gives out typed JSON and keeps the last value while it is not valid", async () => {
    const { page, last, enter } = await render(object({ extra: {} }), {});

    await enter("extra (JSON)", '{"a":1}');
    expect(last()).toEqual({ extra: { a: 1 } });
    await enter("extra (JSON)", "{");
    expect(last()).toEqual({ extra: { a: 1 } });
    expect(textOf(page)).toContain("Not valid JSON yet.");
    await enter("extra (JSON)", "");
    expect(last()).toEqual({ extra: undefined });
    expect(textOf(page)).not.toContain("Not valid JSON yet.");
  });
});
