import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import type { Flow } from "../../core/bindings";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { FlowEditor } from "./flow-editor";

const flow: Flow = {
  version: 1,
  name: "count",
  steps: [{ id: "issues", type: "tool", server: "github", tool: "list_issues", arguments: {} }],
};

describe("FlowEditor", () => {
  it("sets checkOutput with the check box of a tool step and shows the warnings", async () => {
    const ipc = fakeIpc({
      flowGet: { id: "f1", flow, updatedAt: 0 },
      flowValidate: {
        issues: [],
        warnings: [
          { stepId: "issues", code: "noOutputSchema", message: "its result is not checked" },
        ],
        uncheckedServers: [],
      },
      flowToYaml: "version: 1\n",
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    const fixture = TestBed.createComponent(FlowEditor);
    fixture.componentRef.setInput("id", "f1");
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);
    // The checks run after a timer.
    await new Promise((resolve) => setTimeout(resolve, 10));
    await settle(fixture);

    const checks = page.querySelector('[aria-label="Checks"]')!;
    expect(textOf(checks)).toContain("Warning: its result is not checked");
    expect(textOf(checks)).not.toContain("No problems found");

    button(checks as HTMLElement, "issues").click();
    await settle(fixture);
    const box = page.querySelector<HTMLInputElement>('.check input[type="checkbox"]')!;
    expect(box.checked).toBe(false);
    box.click();
    await settle(fixture);
    expect(box.checked).toBe(true);
    await new Promise((resolve) => setTimeout(resolve, 400));

    const validated = ipc.calls.filter((c) => c.command === "flowValidate");
    expect(validated.at(-1)?.args[0]).toMatchObject({
      steps: [{ id: "issues", checkOutput: true }],
    });
  });
});
