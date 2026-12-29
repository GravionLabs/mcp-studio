import type { ComponentFixture } from "@angular/core/testing";
import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import type { Flow, FlowValidation } from "../../core/bindings";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, field, settle, textOf } from "../../../testing/screen";
import { FlowEditor } from "./flow-editor";

/** One step of each kind, with fields the page does not show (the description of an input). */
const flow: Flow = {
  version: 1,
  name: "count",
  steps: [
    {
      id: "inputs",
      type: "input",
      inputs: { repo: { type: "string", description: "owner/name" } },
    },
    { id: "issues", type: "tool", server: "github", tool: "list_issues", arguments: {} },
    {
      id: "summary",
      type: "llm",
      model: "claude-sonnet-5-5",
      system: null,
      prompt: "Summarize {{ steps.issues.result }}",
      tools: [{ server: "github", tool: "get_issue" }],
    },
    { id: "many", type: "condition", expression: "true", then: null, else: null },
    { id: "shape", type: "transform", values: { count: "1" } },
    { id: "outputs", type: "output", outputs: { total: "{{ steps.shape.count }}" } },
  ],
};

const clean: FlowValidation = { issues: [], warnings: [], uncheckedServers: [] };

async function render(answers: CannedAnswers = {}) {
  const ipc = fakeIpc({
    flowGet: { id: "f1", flow, updatedAt: 0 },
    flowValidate: clean,
    flowToYaml: "version: 1\n",
    flowSave: (_id, saved) => ({ id: "f1", flow: saved, updatedAt: 1 }),
    ...answers,
  });
  TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
  const fixture = TestBed.createComponent(FlowEditor);
  fixture.componentRef.setInput("id", "f1");
  const page = fixture.nativeElement as HTMLElement;
  await pause(fixture);
  return { ipc, fixture, page };
}

/** Lets the timers of the checks and of the YAML run. */
async function pause(fixture: ComponentFixture<unknown>, ms = 10): Promise<void> {
  await settle(fixture);
  await new Promise((resolve) => setTimeout(resolve, ms));
  await settle(fixture);
}

async function open(fixture: ComponentFixture<unknown>, page: HTMLElement, id: string) {
  page.querySelector<HTMLElement>(`[aria-label^="Step ${id}, "]`)!.click();
  await settle(fixture);
}

async function change(fixture: ComponentFixture<unknown>, input: HTMLInputElement, text: string) {
  input.value = text;
  input.dispatchEvent(new Event("change"));
  await settle(fixture);
}

/** The flow that Save writes. */
async function save(
  fixture: ComponentFixture<unknown>,
  page: HTMLElement,
  ipc: Awaited<ReturnType<typeof render>>["ipc"],
): Promise<unknown> {
  button(page, "Save").click();
  await settle(fixture);
  return ipc.calls.findLast((c) => c.command === "flowSave")?.args[1];
}

const changed = (id: string, patch: object): Flow =>
  ({ ...flow, steps: flow.steps.map((s) => (s.id === id ? { ...s, ...patch } : s)) }) as Flow;

describe("FlowEditor", () => {
  it("leaves the flow unchanged when every step is opened, and keeps fields it does not show", async () => {
    const { fixture, page, ipc } = await render();

    for (const step of flow.steps) {
      await open(fixture, page, step.id);
      expect(textOf(page.querySelector("legend")!)).toContain(`Step ${step.id}`);
    }
    await pause(fixture, 400);

    expect((button(page, "Save") as HTMLButtonElement).disabled).toBe(true);
    await change(fixture, field(page, "Flow name"), "counted");
    expect(await save(fixture, page, ipc)).toEqual({ ...flow, name: "counted" });
  });

  it("renames an input, chooses its type and keeps its description", async () => {
    const { fixture, page, ipc } = await render();
    await open(fixture, page, "inputs");

    await change(fixture, field(page, "Input name"), "project");
    await choose(fixture, page, "Type of project", "number");

    expect(await save(fixture, page, ipc)).toEqual(
      changed("inputs", { inputs: { project: { type: "number", description: "owner/name" } } }),
    );
  });

  it("takes free text with a reference in the fields of a model step", async () => {
    const { fixture, page, ipc } = await render();
    await open(fixture, page, "summary");

    await change(fixture, field(page, "Prompt"), "List {{ steps.issues.result }}");
    await change(fixture, field(page, "System prompt"), "{{ steps.inputs.repo }}");
    await change(fixture, field(page, "Tool"), "{{ steps.inputs.repo }}");

    expect(await save(fixture, page, ipc)).toEqual(
      changed("summary", {
        prompt: "List {{ steps.issues.result }}",
        system: "{{ steps.inputs.repo }}",
        tools: [{ server: "github", tool: "{{ steps.inputs.repo }}" }],
      }),
    );
  });

  it("changes the arguments of a tool step, and only says why text that is no object is refused", async () => {
    const { fixture, page, ipc } = await render();
    await open(fixture, page, "issues");

    await change(fixture, field(page, "Arguments (JSON)"), "[1]");
    expect(textOf(page)).toContain("The arguments must be a JSON object");
    expect((button(page, "Save") as HTMLButtonElement).disabled).toBe(true);

    await change(fixture, field(page, "Arguments (JSON)"), '{"repo": "{{ steps.inputs.repo }}"}');
    expect(textOf(page)).not.toContain("The arguments must be a JSON object");
    expect(await save(fixture, page, ipc)).toEqual(
      changed("issues", { arguments: { repo: "{{ steps.inputs.repo }}" } }),
    );
  });

  it("sets the jump of a condition and takes it back", async () => {
    const { fixture, page, ipc } = await render();
    await open(fixture, page, "many");

    await choose(fixture, page, "then jump to", "outputs");
    expect(await save(fixture, page, ipc)).toEqual(changed("many", { then: "outputs" }));

    await choose(fixture, page, "then jump to", "the next step");
    expect(await save(fixture, page, ipc)).toEqual(flow);
  });

  it("changes the values of a transform step and the results of an output step", async () => {
    const { fixture, page, ipc } = await render();

    await open(fixture, page, "shape");
    await change(fixture, field(page, "Value of count"), "2");
    await open(fixture, page, "outputs");
    await change(fixture, field(page, "Value of total"), "3");

    expect(await save(fixture, page, ipc)).toEqual({
      ...changed("shape", { values: { count: "2" } }),
      steps: changed("shape", { values: { count: "2" } }).steps.map((s) =>
        s.id === "outputs" ? { ...s, outputs: { total: "3" } } : s,
      ),
    });
  });

  it("switches between the step and the flow as YAML", async () => {
    const { fixture, page } = await render();

    button(page, "Save");
    const tab = (name: string) =>
      Array.from(page.querySelectorAll<HTMLElement>("[role=tab]")).find((t) => textOf(t) === name)!;
    tab("YAML").click();
    await settle(fixture);
    expect(field(page, "Flow as YAML").value).toBe("version: 1\n");

    tab("Step").click();
    await settle(fixture);
    expect(page.querySelector('[aria-label="Flow as YAML"]')).toBeNull();
    expect(textOf(page)).toContain("Select a step in the graph");
  });

  it("sets checkOutput with the check box of a tool step and shows the warnings", async () => {
    const { fixture, page, ipc } = await render({
      flowValidate: {
        ...clean,
        warnings: [
          { stepId: "issues", code: "noOutputSchema", message: "its result is not checked" },
        ],
      },
    });

    const checks = page.querySelector('[aria-label="Checks"]')!;
    expect(textOf(checks)).toContain("Warning: its result is not checked");
    expect(textOf(checks)).not.toContain("No problems found");

    button(checks as HTMLElement, "issues").click();
    await settle(fixture);
    const box = field(page, "Fail when the result breaks the output schema");
    expect(box.checked).toBe(false);
    box.click();
    await settle(fixture);
    expect(box.checked).toBe(true);
    await pause(fixture, 400);

    const validated = ipc.calls.filter((c) => c.command === "flowValidate");
    expect(validated.at(-1)?.args[0]).toEqual(changed("issues", { checkOutput: true }));
  });
});
