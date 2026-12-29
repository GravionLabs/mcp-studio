import { TestBed } from "@angular/core/testing";
import { By } from "@angular/platform-browser";
import { HxDiffView } from "@gravionlabs/helix-code";
import { describe, expect, it } from "vitest";
import { settle, textOf } from "../../../testing/screen";
import { JsonDiffView } from "./json-diff-view";

async function open(before: unknown, after: unknown, ignoreTopLevel: string[] = []) {
  const fixture = TestBed.createComponent(JsonDiffView);
  fixture.componentRef.setInput("before", before);
  fixture.componentRef.setInput("after", after);
  fixture.componentRef.setInput("ignoreTopLevel", ignoreTopLevel);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const diff = () =>
    fixture.debugElement.query(By.directive(HxDiffView))?.componentInstance as
      | HxDiffView
      | undefined;
  return { page, diff };
}

describe("the JSON diff", () => {
  it("shows the summary and both texts, without the ignored keys", async () => {
    const { page, diff } = await open({ id: 1, b: 1, a: 1 }, { id: 2, a: 2, c: 3 }, ["id"]);

    expect(textOf(page.querySelector(".summary") as Element)).toBe(
      "1 changed · 1 added · 1 removed",
    );
    expect(diff()?.original()).toBe('{\n  "a": 1,\n  "b": 1\n}');
    expect(diff()?.modified()).toBe('{\n  "a": 2,\n  "c": 3\n}');
    expect(diff()?.layout()).toBe("auto");
  });

  it("says that equal values do not differ and shows no diff", async () => {
    const { page, diff } = await open({ id: 1, a: 1, b: 2 }, { b: 2, a: 1, id: 2 }, ["id"]);

    expect(textOf(page)).toBe("No differences.");
    expect(diff()).toBeUndefined();
  });
});
