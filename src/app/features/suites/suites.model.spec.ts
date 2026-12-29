import { describe, expect, it, vi } from "vitest";
import type { TestSuite } from "../../core/bindings";
import {
  describeExpectation,
  draftOf,
  exportSuite,
  importSuite,
  isUnsaved,
  matchingTools,
  newCase,
  newSuite,
  problems,
  toInput,
} from "./suites.model";

const suite: TestSuite = {
  id: "s1",
  serverId: "srv",
  name: "Smoke",
  systemPrompt: "Be brief.",
  updatedAt: 1,
  cases: [
    {
      id: "c1",
      input: "Open issues?",
      expectation: { kind: "tool", name: "list_issues" },
      notes: null,
    },
    { id: "c2", input: "Hello", expectation: { kind: "noTool" }, notes: "greeting" },
    {
      id: "c3",
      input: "Which repo?",
      expectation: { kind: "answer", contains: "a/b" },
      notes: null,
    },
  ],
};

describe("draftOf and toInput", () => {
  it("round-trips a suite through the form", () => {
    const draft = draftOf(suite);
    expect(draft.cases.map((c) => [c.kind, c.value])).toEqual([
      ["tool", "list_issues"],
      ["noTool", ""],
      ["answer", "a/b"],
    ]);
    expect(toInput("srv", draft)).toEqual({
      serverId: "srv",
      name: "Smoke",
      systemPrompt: "Be brief.",
      cases: [
        {
          id: "c1",
          input: "Open issues?",
          expectation: { kind: "tool", name: "list_issues" },
          notes: null,
        },
        { id: "c2", input: "Hello", expectation: { kind: "noTool" }, notes: "greeting" },
        {
          id: "c3",
          input: "Which repo?",
          expectation: { kind: "answer", contains: "a/b" },
          notes: null,
        },
      ],
    });
  });

  it("trims text and turns blank optional fields into null", () => {
    const draft = newSuite();
    draft.name = "  S  ";
    draft.systemPrompt = "   ";
    const first = draft.cases[0]!;
    first.input = "  Hi  ";
    first.value = " tool ";
    first.notes = " ";
    expect(toInput("srv", draft)).toMatchObject({
      name: "S",
      systemPrompt: null,
      cases: [{ id: null, input: "Hi", expectation: { kind: "tool", name: "tool" }, notes: null }],
    });
  });

  it("gives every row its own key", () => {
    const keys = draftOf(suite).cases.map((c) => c.key);
    expect(new Set(keys).size).toBe(3);
    expect(newCase().key).not.toBe(newCase().key);
  });
});

describe("problems", () => {
  it("accepts a complete suite and a suite without cases", () => {
    expect(problems(draftOf(suite))).toEqual([]);
    expect(problems({ id: null, name: "x", systemPrompt: "", cases: [] })).toEqual([]);
  });

  it("lists what is missing, by case", () => {
    const draft = newSuite();
    draft.cases.push(newCase("answer"), newCase("noTool"));
    draft.cases[2]!.input = "x";
    expect(problems(draft)).toEqual([
      "The suite needs a name.",
      "Case 1 has no input.",
      "Case 1 names no tool.",
      "Case 2 has no input.",
      "Case 2 says nothing about the answer.",
    ]);
  });
});

describe("describeExpectation", () => {
  it("says it in words", () => {
    expect(describeExpectation({ kind: "tool", name: "t" })).toBe("calls t");
    expect(describeExpectation({ kind: "noTool" })).toBe("calls no tool");
    expect(describeExpectation({ kind: "answer", contains: "a/b" })).toBe("answers with “a/b”");
  });
});

/** Fake services; the dialogs answer with a path unless a test says otherwise. */
function services() {
  return {
    ipc: {
      testSuiteExport: vi.fn(() => Promise.resolve()),
      testSuiteImport: vi.fn(() => Promise.resolve(suite)),
    },
    files: {
      pickSavePath: vi.fn((): Promise<string | null> => Promise.resolve("/tmp/smoke.yaml")),
      pickOpenPath: vi.fn((): Promise<string | null> => Promise.resolve("/tmp/smoke.yaml")),
    },
    toasts: { success: vi.fn(), fail: vi.fn() },
  };
}

describe("exportSuite", () => {
  it("writes the suite to the picked file", async () => {
    const fake = services();
    await exportSuite(fake, suite);
    expect(fake.files.pickSavePath).toHaveBeenCalledWith("smoke.yaml", "yaml");
    expect(fake.ipc.testSuiteExport).toHaveBeenCalledExactlyOnceWith("s1", "/tmp/smoke.yaml");
    expect(fake.toasts.success).toHaveBeenCalledWith("Exported Smoke");
  });

  it("does nothing when the dialog is cancelled", async () => {
    const fake = services();
    fake.files.pickSavePath.mockResolvedValue(null);
    await exportSuite(fake, suite);
    expect(fake.ipc.testSuiteExport).not.toHaveBeenCalled();
    expect(fake.toasts.success).not.toHaveBeenCalled();
    expect(fake.toasts.fail).not.toHaveBeenCalled();
  });

  it("reports a failure", async () => {
    const fake = services();
    fake.ipc.testSuiteExport.mockRejectedValue("disk full");
    await exportSuite(fake, suite);
    expect(fake.toasts.fail).toHaveBeenCalledWith("Could not export the suite", "disk full");
    expect(fake.toasts.success).not.toHaveBeenCalled();
  });
});

describe("importSuite", () => {
  it("imports the picked file and returns the suite", async () => {
    const fake = services();
    await expect(importSuite(fake)).resolves.toBe(suite);
    expect(fake.files.pickOpenPath).toHaveBeenCalledWith(["yaml", "yml"]);
    expect(fake.ipc.testSuiteImport).toHaveBeenCalledExactlyOnceWith("/tmp/smoke.yaml");
    expect(fake.toasts.success).toHaveBeenCalledWith("Imported Smoke");
  });

  it("does nothing when the dialog is cancelled", async () => {
    const fake = services();
    fake.files.pickOpenPath.mockResolvedValue(null);
    await expect(importSuite(fake)).resolves.toBeNull();
    expect(fake.ipc.testSuiteImport).not.toHaveBeenCalled();
    expect(fake.toasts.success).not.toHaveBeenCalled();
    expect(fake.toasts.fail).not.toHaveBeenCalled();
  });

  it("reports why a file was rejected", async () => {
    const fake = services();
    fake.ipc.testSuiteImport.mockRejectedValue("there is no server named x");
    await expect(importSuite(fake)).resolves.toBeNull();
    expect(fake.toasts.fail).toHaveBeenCalledWith(
      "Could not import the suite",
      "there is no server named x",
    );
  });
});

describe("isUnsaved", () => {
  it("tells whether the form differs from the saved suite", () => {
    const draft = draftOf(suite);
    expect(isUnsaved("srv", draft, [suite])).toBe(false);
    expect(isUnsaved("srv", { ...draft, name: "Smoke " }, [suite])).toBe(false);
    expect(isUnsaved("srv", { ...draft, name: "Other" }, [suite])).toBe(true);
    expect(isUnsaved("srv", { ...draft, cases: draft.cases.slice(1) }, [suite])).toBe(true);
    expect(isUnsaved("srv", newSuite(), [suite])).toBe(false);
  });
});

describe("matchingTools", () => {
  const names = ["list_issues", "create_issue", "getUser"];

  it("offers every tool for no text", () => {
    expect(matchingTools(names, "")).toEqual(names);
  });

  it("offers the names that contain the text, ignoring case", () => {
    expect(matchingTools(names, "ISSUE")).toEqual(["list_issues", "create_issue"]);
    expect(matchingTools(names, "user")).toEqual(["getUser"]);
  });

  it("offers nothing when no name matches", () => {
    expect(matchingTools(names, "delete")).toEqual([]);
  });
});
