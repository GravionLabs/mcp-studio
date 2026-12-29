import { TestBed } from "@angular/core/testing";
import { beforeEach, describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, settle, textOf } from "../../../testing/screen";
import type { Environment } from "../../core/bindings";
import { KEY_VALUE_STORE } from "../../core/storage";
import { EnvironmentsStore } from "../../features/environments/environments.store";
import { PaneLayoutService } from "../pane-layout.service";
import { Toolbar } from "./toolbar";

const STAGING: Environment = { id: "s", name: "Staging", variables: {} } as Environment;

beforeEach(() => localStorage.clear());

async function render(environments: Environment[]) {
  const ipc = fakeIpc({
    environmentList: environments,
    proxySetEnvironment: null,
  });
  const stored = new Map<string, string>();
  TestBed.configureTestingModule({
    providers: [
      ...ipc.providers,
      {
        provide: KEY_VALUE_STORE,
        useValue: {
          get: (key: string) => stored.get(key) ?? null,
          set: (key: string, value: string) => void stored.set(key, value),
        },
      },
    ],
  });
  const store = TestBed.inject(EnvironmentsStore);
  await store.load();
  const fixture = TestBed.createComponent(Toolbar);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const shown = () => textOf(page.querySelector(".hx-select-trigger") as Element);
  return { fixture, page, store, shown };
}

describe("Toolbar", () => {
  it("activates the chosen environment and none again", async () => {
    const { fixture, page, store, shown } = await render([STAGING]);
    expect(shown()).toBe("None");

    await choose(fixture, page, "Environment", "Staging");
    expect(store.activeId()).toBe("s");
    expect(shown()).toBe("Staging");

    await choose(fixture, page, "Environment", "None");
    expect(store.activeId()).toBeNull();
  });

  it("offers only None without environments", async () => {
    const { fixture, page, shown } = await render([]);
    expect(shown()).toBe("None");
    await expect(choose(fixture, page, "Environment", "Staging")).rejects.toThrow(
      'no option "Staging" among: None',
    );
  });

  it("shows and hides the inspector", async () => {
    const { fixture, page } = await render([]);
    const layout = TestBed.inject(PaneLayoutService);
    const open = layout.inspectorOpen();

    button(page, open ? "Hide inspector" : "Show inspector").click();
    await settle(fixture);

    expect(layout.inspectorOpen()).toBe(!open);
    expect(button(page, open ? "Show inspector" : "Hide inspector")).toBeTruthy();
  });
});
