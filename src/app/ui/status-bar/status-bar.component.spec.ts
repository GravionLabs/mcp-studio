import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { type CannedAnswers, fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf } from "../../../testing/screen";
import { ConnectionStatusService } from "../../core/connection-status.service";
import { UpdateService } from "../../core/update.service";
import { StatusBar } from "./status-bar";

const UPDATE = { version: "1.5.0", currentVersion: "1.4.0", notes: "Faster" };

async function render(answers: CannedAnswers = {}) {
  const ipc = fakeIpc(answers);
  TestBed.configureTestingModule({ providers: ipc.providers });
  const fixture = TestBed.createComponent(StatusBar);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const entries = (group: "start" | "end") =>
    Array.from(page.querySelectorAll(`.hx-status-${group} > hx-status-item`), textOf);
  const errors = () => Array.from(page.querySelectorAll(".hx-status-error"), textOf);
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
    calls: () => ipc.calls.map((call) => call.command),
    status: TestBed.inject(ConnectionStatusService),
    updates: TestBed.inject(UpdateService),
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

  it("checks for an update and installs the one it found", async () => {
    const { page, entries, click, calls } = await render({
      updateCheck: UPDATE,
      updateInstall: undefined,
    });

    await click("Check for updates");

    expect(entries("end")).toEqual(["Version 1.5.0 is available", "Install and restart"]);
    expect(page.querySelector('[title="Faster"]')).not.toBeNull();

    await click("Install and restart");

    expect(entries("end")).toEqual(["Installing update…"]);
    expect(calls()).toEqual(["updateCheck", "updateInstall"]);
  });

  it("says that the app is up to date", async () => {
    const { entries, click } = await render({ updateCheck: null });

    await click("Check for updates");

    expect(entries("end")).toEqual(["MCP Studio is up to date"]);
  });

  it("shows a check that is running, without a button", async () => {
    const { fixture, page, entries, updates } = await render();

    updates.state.set("checking");
    await settle(fixture);

    expect(entries("end")).toEqual(["Checking for updates…"]);
    expect(page.querySelector("button")).toBeNull();
  });

  it("shows a failed check as an error and checks again on Retry", async () => {
    let attempts = 0;
    const { entries, errors, click } = await render({
      updateCheck: () => {
        if (++attempts === 1) throw new Error("network down");
        return null;
      },
    });

    await click("Check for updates");

    expect(entries("end")).toEqual(["Error: network down", "Retry"]);
    expect(errors()).toEqual(["Error: network down"]);

    await click("Retry");

    expect(entries("end")).toEqual(["MCP Studio is up to date"]);
  });
});
