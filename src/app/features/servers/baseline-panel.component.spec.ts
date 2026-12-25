import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import type { BaselineComparison } from "../../core/bindings";
import { FileDialogService } from "../../core/file-dialog.service";
import { IpcError } from "../../core/ipc-error";
import { BaselinePanel } from "./baseline-panel";

const side: BaselineComparison["before"] = {
  format: "mcp-studio-baseline",
  version: 1,
  server: { name: "Weather", version: "1.0.0" },
  protocolVersion: "2025-11-25",
  tools: [],
  resources: [],
  resourceTemplates: [],
  prompts: [],
};

const compared = (changes: BaselineComparison["comparison"]["changes"]): BaselineComparison => ({
  before: side,
  after: { ...side, server: { name: "Weather", version: "2.0.0" } },
  comparison: { changes, tools: [], tokensBefore: 0, tokensAfter: 0, tokenSource: "estimate" },
});

async function render(answer: () => BaselineComparison) {
  const ipc = fakeIpc({ baselineCompare: answer });
  TestBed.configureTestingModule({
    providers: [
      ...ipc.providers,
      { provide: FileDialogService, useValue: { pickOpenPath: async () => "/tmp/b.json" } },
    ],
  });
  const fixture = TestBed.createComponent(BaselinePanel);
  fixture.componentRef.setInput("serverId", "s1");
  fixture.componentRef.setInput("serverName", "Weather");
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const compare = async () => {
    button(page, "Compare with baseline…").click();
    await settle(fixture);
  };
  return { fixture, page, compare };
}

describe("BaselinePanel", () => {
  it("shows the changes, and drops them for another server", async () => {
    const { fixture, page, compare } = await render(() =>
      compared([
        {
          kind: "changed",
          subject: "server",
          name: "Weather",
          path: "version",
          impact: "compatible",
          message: "version changed",
        },
      ]),
    );
    expect(button(page, "Save baseline…")).toBeTruthy();
    await compare();
    expect(textOf(page)).toContain("Compatible changes");
    expect(textOf(page)).toContain("Server Weather — version changed");
    expect(textOf(page.querySelector(".diff tbody")!)).toBe("/version1.0.02.0.0");

    fixture.componentRef.setInput("serverId", "s2");
    await settle(fixture);
    expect(textOf(page)).not.toContain("Compatible changes");
  });

  it("says when nothing changed, and shows why a file is refused instead", async () => {
    let refused = false;
    const { fixture, page, compare } = await render(() => {
      if (refused) throw new IpcError("baseline_compare", "unsupported baseline version 2");
      return compared([]);
    });
    button(page, "Compare with baseline…").click();
    fixture.detectChanges();
    // No second run can start while one is under way.
    expect(button(page, "Compare with baseline…").hasAttribute("disabled")).toBe(true);
    expect(button(page, "Save baseline…").hasAttribute("disabled")).toBe(true);
    await settle(fixture);
    expect(button(page, "Save baseline…").hasAttribute("disabled")).toBe(false);
    expect(textOf(page)).toContain("No changes: the server matches the baseline.");

    refused = true;
    await compare();
    expect(textOf(page.querySelector("[role=alert]")!)).toBe("unsupported baseline version 2");
    expect(textOf(page)).not.toContain("No changes");
  });
});
