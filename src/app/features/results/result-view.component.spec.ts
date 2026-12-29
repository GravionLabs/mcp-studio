import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { settle, textOf } from "../../../testing/screen";
import { ResultView } from "./result-view";

describe("ResultView", () => {
  it("shows the content of a server as text, images and audio, never as markup", async () => {
    const fixture = TestBed.createComponent(ResultView);
    fixture.componentRef.setInput("result", {
      blocks: [
        { kind: "text", text: "<img src=x onerror=alert(1)>", json: false },
        { kind: "image", src: "data:image/png;base64,AAAA", mimeType: "image/png" },
        { kind: "audio", src: "data:audio/wav;base64,AAAA", mimeType: "audio/wav" },
        { kind: "resource", uri: "file:///a", mimeType: null, text: "<b>bold</b>", blob: null },
        { kind: "resourceLink", uri: "file:///b", name: "<i>b</i>", description: null },
      ],
      structured: undefined,
      isError: false,
    });
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    expect(Array.from(page.querySelectorAll("pre"), textOf)).toEqual([
      "<img src=x onerror=alert(1)>",
      "<b>bold</b>",
    ]);
    expect(textOf(page.querySelector(".link strong")!)).toBe("<i>b</i>");
    expect(page.querySelectorAll("b, i")).toHaveLength(0);
    expect(Array.from(page.querySelectorAll("img"), (i) => i.getAttribute("src"))).toEqual([
      "data:image/png;base64,AAAA",
    ]);
    expect(page.querySelector("audio")!.getAttribute("src")).toBe("data:audio/wav;base64,AAAA");
  });

  it("lists the violations of the output schema", async () => {
    const fixture = TestBed.createComponent(ResultView);
    fixture.componentRef.setInput("result", { blocks: [], structured: {}, isError: false });
    fixture.componentRef.setInput("outputCheck", {
      status: "violations",
      violations: [
        { pointer: "/temp", message: "is not a number" },
        { pointer: "", message: "misses city" },
      ],
    });
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    expect(textOf(page.querySelector("[role=status]")!)).toBe("Output schema: 2 violations");
    expect(Array.from(page.querySelectorAll("li"), textOf)).toEqual([
      "/temp: is not a number",
      "(whole value): misses city",
    ]);
  });
});
