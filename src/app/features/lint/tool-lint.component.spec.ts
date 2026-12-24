import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import type { LintReport } from "../../core/bindings";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { ToolLint } from "./tool-lint";

const report = (tool: string): LintReport => ({
  findings: [
    { tool, rule: "undeclaredOutput", severity: "info", message: "no schema", related: [] },
  ],
  toolsChecked: 1,
  totalTokens: 10,
});

describe("ToolLint", () => {
  it("lints with the history of the server and shows the finding like the others", async () => {
    const ipc = fakeIpc({ toolsLint: report("get_forecast") });
    TestBed.configureTestingModule({ providers: ipc.providers });
    const fixture = TestBed.createComponent(ToolLint);
    fixture.componentRef.setInput("serverId", "s1");
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;

    button(page, "Show details").click();
    await settle(fixture);

    expect(ipc.calls).toEqual([{ command: "toolsLint", args: ["s1", []] }]);
    expect(textOf(page.querySelector("li.info")!)).toBe("info Undeclared output: no schema");
  });

  it("ignores the answer for a server that is no longer shown", async () => {
    let answerFirst: (r: LintReport) => void = () => undefined;
    const ipc = fakeIpc({
      toolsLint: (serverId) =>
        serverId === "s1"
          ? (new Promise<LintReport>((resolve) => (answerFirst = resolve)) as never)
          : report("second"),
    });
    TestBed.configureTestingModule({ providers: ipc.providers });
    const fixture = TestBed.createComponent(ToolLint);
    fixture.componentRef.setInput("serverId", "s1");
    await settle(fixture);
    fixture.componentRef.setInput("serverId", "s2");
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;
    button(page, "Show details").click();

    answerFirst(report("first"));
    await settle(fixture);

    expect(textOf(page.querySelector(".group strong")!)).toBe("second");
  });
});
