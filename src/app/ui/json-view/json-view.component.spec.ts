import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { JsonView } from "./json-view";

async function shown(value: unknown) {
  const fixture = TestBed.createComponent(JsonView);
  fixture.componentRef.setInput("value", value);
  await fixture.whenStable();
  return (fixture.nativeElement as HTMLElement).querySelector("pre")!.textContent;
}

describe("JsonView", () => {
  it("indents an object and a JSON text", async () => {
    expect(await shown({ a: 1 })).toBe('{\n  "a": 1\n}');
    expect(await shown("[1]")).toBe("[\n  1\n]");
  });

  it("shows other text as it is, and nothing without a value", async () => {
    expect(await shown("not json {")).toBe("not json {");
    expect(await shown(undefined)).toBe("");
  });
});
