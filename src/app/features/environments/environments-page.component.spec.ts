import { TestBed } from "@angular/core/testing";
import { HxConfirmationService } from "@gravionlabs/helix-ui";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, field, settle, textOf, type } from "../../../testing/screen";
import type { Environment } from "../../core/bindings";
import { KEY_VALUE_STORE, memoryStore } from "../../core/storage";
import { EnvironmentsPage } from "./environments-page";
import { EnvironmentsStore } from "./environments.store";

const dev: Environment = {
  id: "e1",
  name: "dev",
  variables: { token: "keyring:s1" },
};
const prod: Environment = { id: "e2", name: "prod", variables: {} };

async function show(canned: CannedAnswers = {}) {
  const ipc = fakeIpc({
    environmentList: [dev, prod],
    proxySetEnvironment: undefined,
    ...canned,
  });
  TestBed.configureTestingModule({
    providers: [
      ...ipc.providers,
      { provide: KEY_VALUE_STORE, useValue: memoryStore({ "mcp-studio.activeEnvironment": "e1" }) },
    ],
  });
  await TestBed.inject(EnvironmentsStore).load();
  const fixture = TestBed.createComponent(EnvironmentsPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const press = async (label: string) => {
    button(page, label).click();
    await settle(fixture);
  };
  const rows = () => Array.from(page.querySelectorAll("button[hx-list-row]"), textOf);
  const called = (command: string) => ipc.calls.filter((call) => call.command === command);
  return { fixture, page, press, rows, called };
}

describe("EnvironmentsPage", () => {
  it("marks the active environment and moves the mark with Make active", async () => {
    const { page, press, rows } = await show();

    expect(rows()).toEqual(["dev active", "prod"]);

    await press("prod");
    await press("Make active");

    expect(rows()).toEqual(["dev", "prod active"]);
    expect(button(page, "Deactivate")).toBeTruthy();
  });

  it("keeps a stored secret masked and saves the edited name with its reference", async () => {
    const { fixture, page, press, called } = await show({
      environmentUpdate: (id, input) => ({ id, ...input }),
    });

    const value = field(page, "Value, row 1 (token)");
    expect([value.type, value.value]).toEqual(["password", ""]);

    type(field(page, "Name"), "staging");
    await settle(fixture);
    await press("Save");

    expect(called("environmentUpdate")[0]?.args).toEqual([
      "e1",
      { name: "staging", variables: dev.variables },
    ]);
    expect(called("secretSet")).toEqual([]);
  });

  it("asks before it deletes", async () => {
    const { press, rows, called } = await show({ environmentRemove: undefined });
    const confirm = vi
      .spyOn(TestBed.inject(HxConfirmationService), "confirmAsync")
      .mockResolvedValue(false);

    await press("Delete");

    expect(called("environmentRemove")).toEqual([]);

    confirm.mockResolvedValue(true);
    await press("Delete");

    expect(rows()).toEqual(["prod"]);
  });
});
