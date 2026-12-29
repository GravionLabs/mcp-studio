import { signal } from "@angular/core";
import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, field, settle, textOf, type } from "../../../testing/screen";
import type { TestSuite, VariantResult } from "../../core/bindings";
import { ServersStore } from "../servers/servers.store";
import { ComparePage } from "./compare-page";

const suite = (id: string, name: string): TestSuite => ({
  id,
  serverId: "b",
  name,
  systemPrompt: null,
  createdAt: 1,
  updatedAt: 1,
  cases: [],
});

const result: VariantResult = {
  variant: { id: "baseline", label: "Current", systemPrompt: null, toolDescriptions: {} },
  passed: 1,
  total: 2,
  inputTokens: 10,
  outputTokens: 5,
  definitionTokens: 3,
  results: [
    {
      caseId: "c1",
      input: "Open?",
      passed: true,
      calledTool: "list_issues",
      answer: "",
      error: null,
      inputTokens: 5,
      outputTokens: 2,
    },
    {
      caseId: "c2",
      input: "Hello",
      passed: false,
      calledTool: null,
      answer: "Hi",
      error: null,
      inputTokens: 5,
      outputTokens: 3,
    },
  ],
};

describe("the Compare variants page", () => {
  it("runs the chosen suite with the chosen model and shows the result", async () => {
    const ipc = fakeIpc({
      testSuiteList: (serverId) =>
        serverId === "b" ? [suite("s1", "Smoke"), suite("s2", "Issues")] : [],
      variantsRun: undefined,
    });
    TestBed.configureTestingModule({
      providers: [
        ...ipc.providers,
        {
          provide: ServersStore,
          useValue: {
            servers: signal([
              { id: "a", name: "Empty" },
              { id: "b", name: "GitHub" },
            ]),
          },
        },
      ],
    });
    const fixture = TestBed.createComponent(ComparePage);
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;

    await choose(fixture, page, "Server", "GitHub");
    await choose(fixture, page, "Suite", "Issues");
    type(field(page, "Model"), "some-model");
    button(page, "Run baseline").click();
    await settle(fixture);

    const request = ipc.calls.find((call) => call.command === "variantsRun")?.args[0];
    expect(request).toMatchObject({ suiteId: "s2", model: "some-model" });

    const { runId } = request as { runId: string };
    ipc.emit("eval://event", { type: "variant_done", runId, result });
    await settle(fixture);

    const rows = Array.from(page.querySelectorAll("tbody tr"), (row) =>
      Array.from(row.querySelectorAll("td"), textOf),
    );
    expect(rows).toEqual([
      ["Current", "50 %", "1 / 2", "10", "5", "3"],
      ["Open?", "✓ called list_issues"],
      ["Hello", "✗ answered"],
    ]);
    expect(
      Array.from(page.querySelectorAll("[role=img]"), (mark) => mark.getAttribute("aria-label")),
    ).toEqual(["Passed", "Failed"]);
    expect(page.querySelectorAll('[role=region][tabindex="0"] table[hx-table]')).toHaveLength(2);
  });
});
