import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import type { LintReport } from "../../core/bindings";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { TauriIpcService } from "../../core/tauri-ipc.service";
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
    expect(textOf(page.querySelector("li.info")!)).toBe("infoUndeclared output: no schema");
  });

  it("tells each severity by its name and its color", async () => {
    const finding = (severity: "error" | "warning" | "info") => ({
      tool: "t",
      rule: "undeclaredOutput" as const,
      severity,
      message: "m",
      related: [],
    });
    const ipc = fakeIpc({
      toolsLint: {
        findings: [finding("error"), finding("warning"), finding("info")],
        toolsChecked: 1,
        totalTokens: 10,
      },
    });
    TestBed.configureTestingModule({ providers: ipc.providers });
    const fixture = TestBed.createComponent(ToolLint);
    fixture.componentRef.setInput("serverId", "s1");
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;

    button(page, "Show details").click();
    await settle(fixture);

    const tags = Array.from(page.querySelectorAll("li hx-tag"));
    expect(tags.map((tag) => textOf(tag))).toEqual(["error", "warning", "info"]);
    expect(tags.map((tag) => tag.className.match(/hx-tag-(danger|warn|info)\b/)?.[1])).toEqual([
      "danger",
      "warn",
      "info",
    ]);
  });

  it("ignores the answer for a server that is no longer shown", async () => {
    let answerFirst: (r: LintReport) => void = () => undefined;
    const first = new Promise<LintReport>((resolve) => (answerFirst = resolve));
    const ipc = fakeIpc({});
    TestBed.configureTestingModule({ providers: ipc.providers });
    // A canned answer of the fake is copied, so it cannot be one that is still pending.
    TestBed.inject(TauriIpcService).toolsLint = (serverId) =>
      serverId === "s1" ? first : Promise.resolve(report("second"));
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
