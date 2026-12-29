import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import type { ImportCandidate } from "../../core/bindings";
import { FileDialogService } from "../../core/file-dialog.service";
import { ImportPage } from "./import-page";

const candidate = (name: string, over: Partial<ImportCandidate> = {}): ImportCandidate => ({
  input: {
    name,
    transport: "stdio",
    command: "npx",
    args: [name],
    env: {},
    cwd: null,
    url: null,
    headers: {},
    tags: [],
  },
  origin: "top level",
  duplicate: false,
  unsupported: null,
  ...over,
});

async function show(candidates: ImportCandidate[]) {
  const ipc = fakeIpc({
    importSources: [{ label: "Claude Desktop", path: "/c.json", exists: true }],
    importPreview: candidates,
    importApply: { created: 1, renamed: 0, secretsMoved: 0, failed: [] },
    serverList: [],
  });
  const picked: string[] = [];
  const files = {
    pickOpenPath: async () => {
      picked.push("asked");
      return "/chosen.json";
    },
  };
  TestBed.configureTestingModule({
    providers: [
      provideRouter([]),
      ...ipc.providers,
      { provide: FileDialogService, useValue: files },
    ],
  });
  const fixture = TestBed.createComponent(ImportPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const press = async (element: HTMLElement) => {
    element.click();
    await settle(fixture);
  };
  const boxes = () => Array.from(page.querySelectorAll<HTMLInputElement>('input[type="checkbox"]'));
  const submit = () =>
    Array.from(page.querySelectorAll<HTMLButtonElement>(".actions button")).at(0)!;
  return { ipc, page, press, boxes, submit, picked };
}

describe("ImportPage", () => {
  const three = [
    candidate("a"),
    candidate("b"),
    candidate("c", { unsupported: "legacy SSE transport" }),
  ];

  it("selects single servers or all, tells how many and imports those", async () => {
    const { ipc, page, press, boxes, submit } = await show(three);
    await press(button(page, "Claude Desktop"));

    await press(button(page, "Select none"));
    expect(textOf(submit())).toBe("Import 0 server(s)");
    expect(submit().disabled).toBe(true);

    await press(button(page, "Select all"));
    expect(textOf(submit())).toBe("Import 2 server(s)");
    expect(boxes().map((box) => [box.checked, box.disabled])).toEqual([
      [true, false],
      [true, false],
      [false, true],
    ]);

    await press(boxes()[0]!);
    expect(textOf(submit())).toBe("Import 1 server(s)");

    await press(submit());
    const applied = ipc.calls.find((call) => call.command === "importApply")!.args[0];
    expect(applied).toMatchObject([{ name: "b" }]);
  });

  it("previews a chosen file and writes nothing before Import", async () => {
    const { ipc, page, press } = await show(three);

    await press(button(page, "Choose a file…"));

    expect(textOf(page.querySelector(".file")!)).toBe("/chosen.json");
    expect(ipc.calls.map((call) => call.command)).not.toContain("importApply");
  });

  it("offers another file when a file defines no servers", async () => {
    const { page, press, picked } = await show([]);
    await press(button(page, "Claude Desktop"));

    const empty = page.querySelector("hx-empty-state")!;
    expect(textOf(empty)).toContain("This file defines no servers.");
    await press(button(empty, "Choose a file…"));

    expect(picked).toEqual(["asked"]);
  });
});
