import { TestBed } from "@angular/core/testing";
import {
  HX_UPDATE_BACKEND,
  HX_UPDATE_CURRENT_MS,
  type HxUpdateBackend,
} from "@gravionlabs/helix-app";
import { afterEach, describe, expect, it, vi } from "vitest";
import { button, settle, textOf } from "../../../testing/screen";
import { ConnectionStatusService } from "../../core/connection-status.service";
import { StatusBar } from "./status-bar";

const UPDATE = { version: "1.5.0", notes: "Faster", date: null };

afterEach(() => void vi.useRealTimers());

async function render() {
  const updates = {
    check: vi.fn<HxUpdateBackend["check"]>().mockResolvedValue(null),
    install: vi.fn<HxUpdateBackend["install"]>().mockResolvedValue(undefined),
    relaunch: vi.fn<HxUpdateBackend["relaunch"]>().mockResolvedValue(undefined),
  };
  TestBed.configureTestingModule({
    providers: [{ provide: HX_UPDATE_BACKEND, useValue: updates }],
  });
  const fixture = TestBed.createComponent(StatusBar);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const entries = (group: "start" | "end") =>
    Array.from(page.querySelectorAll(`.hx-status-${group} .hx-status-control`), textOf);
  const errors = () => Array.from(page.querySelectorAll(".hx-status-error"), textOf);
  const label = () => {
    const control = page.querySelector("hx-status-update .hx-status-control");
    return control && textOf(control);
  };
  const details = () => {
    const found = page.querySelector("hx-status-update .hx-status-popover");
    if (!found) throw new Error("the details of the update are closed");
    return found;
  };
  const click = async (label: string) => {
    button(page, label).click();
    await settle(fixture);
  };
  return {
    fixture,
    page,
    entries,
    errors,
    click,
    status: TestBed.inject(ConnectionStatusService),
    label,
    details,
    updates,
  };
}

describe("StatusBar", () => {
  it("shows no error entry while no server has failed", async () => {
    const { entries, errors } = await render();

    expect(entries("start")).toEqual(["0 connected"]);
    expect(entries("end")).toEqual(["Check for updates"]);
    expect(errors()).toEqual([]);
  });

  it("counts the servers and gives errors the error tone and a text", async () => {
    const { fixture, page, entries, errors, status } = await render();

    status.update({ serverId: "a", state: "connected" });
    status.update({ serverId: "b", state: "error", message: "spawn failed" });
    status.update({ serverId: "c", state: "error" });
    await settle(fixture);

    expect(entries("start")).toEqual(["1 connected", "2 with errors"]);
    expect(entries("end")).toEqual(["Error: spawn failed", "Check for updates"]);
    expect(errors()).toEqual(["2 with errors", "Error: spawn failed"]);
    expect(page.querySelector('[title="spawn failed"]')).not.toBeNull();
  });

  it("looks for no update until the user asks for it", async () => {
    const { entries, updates } = await render();

    expect(entries("end")).toEqual(["Check for updates"]);
    expect(updates.check).not.toHaveBeenCalled();
  });

  it("shows a running check, then that the app is up to date, and offers the check again", async () => {
    const { entries, click, updates, fixture } = await render();
    const answer = Promise.withResolvers<null>();
    updates.check.mockReturnValueOnce(answer.promise);

    await click("Check for updates");
    expect(entries("end")).toEqual(["Checking for updates"]);

    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
    answer.resolve(null);
    await vi.advanceTimersByTimeAsync(0);
    fixture.detectChanges();
    expect(entries("end")).toEqual(["Up to date"]);

    await vi.advanceTimersByTimeAsync(HX_UPDATE_CURRENT_MS);
    fixture.detectChanges();
    expect(entries("end")).toEqual(["Check for updates"]);
  });

  it("shows an available update and installs it only on a click", async () => {
    const { click, label, details, updates, fixture } = await render();
    updates.check.mockResolvedValueOnce(UPDATE);
    const installed = Promise.withResolvers<void>();
    updates.install.mockImplementationOnce((onProgress) => {
      onProgress?.(40);
      return installed.promise;
    });

    await click("Check for updates");
    expect(label()).toBe("Update 1.5.0");

    await click("Update 1.5.0");
    expect(textOf(details())).toContain("Faster");
    expect(updates.install).not.toHaveBeenCalled();

    button(details(), "Install and restart").click();
    await settle(fixture);
    expect(label()).toBe("Installing update 40%");
    expect(updates.install).toHaveBeenCalledOnce();
  });

  it("shows a failed check with its reason and repeats it", async () => {
    const { click, label, details, updates, fixture } = await render();
    updates.check.mockRejectedValueOnce(new Error("network down")).mockResolvedValueOnce(UPDATE);

    await click("Check for updates");
    expect(label()).toBe("Update failed");

    await click("Update failed");
    expect(textOf(details())).toContain("network down");

    button(details(), "Try again").click();
    await settle(fixture);
    expect(label()).toBe("Update 1.5.0");
  });

  it("shows a failed installation and installs the same update again", async () => {
    const { click, label, details, updates, fixture } = await render();
    updates.check.mockResolvedValueOnce(UPDATE);
    updates.install.mockRejectedValueOnce(new Error("bad signature"));

    await click("Check for updates");
    await click("Update 1.5.0");
    button(details(), "Install and restart").click();
    await settle(fixture);
    expect(label()).toBe("Update failed");
    expect(textOf(details())).toContain("bad signature");

    button(details(), "Try again").click();
    await settle(fixture);
    expect(updates.install).toHaveBeenCalledTimes(2);
    expect(updates.check).toHaveBeenCalledOnce();
  });
});
