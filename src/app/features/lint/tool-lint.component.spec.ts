import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { ToolLint } from "./tool-lint";

describe("ToolLint", () => {
  it("shows security findings in their group and definition text as text", async () => {
    const message = 'the description has a tag: "<img src=x onerror=alert(1)><IMPORTANT>"';
    const ipc = fakeIpc({
      toolsLint: {
        findings: [
          {
            tool: "<b>steer</b>",
            rule: "instructionToModel",
            severity: "warning",
            message,
            related: [],
          },
        ],
        toolsChecked: 1,
        totalTokens: 10,
      },
    });
    TestBed.configureTestingModule({ providers: ipc.providers });
    const fixture = TestBed.createComponent(ToolLint);
    fixture.componentRef.setInput("serverId", "s");
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);
    button(page, "Show details").click();
    await settle(fixture);

    expect(textOf(page.querySelector("h4")!)).toBe("Security");
    expect(textOf(page.querySelector("li")!)).toContain(message);
    expect(textOf(page.querySelector(".group strong")!)).toBe("<b>steer</b>");
    expect(page.querySelector("img, b")).toBeNull();
  });
});
