import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { WEATHER } from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { choose, settle, textOf } from "../../../testing/screen";
import { LogLevel } from "./log-level";

async function show(hasLogging: boolean, logLevel: string | null = null) {
  const ipc = fakeIpc({
    serverDetails: {
      protocolVersion: "2025-11-25",
      requestedProtocolVersion: null,
      name: "Weather",
      version: "1.4.0",
      instructions: null,
      capabilities: {},
      hasTools: true,
      hasResources: false,
      hasPrompts: false,
      canSubscribe: false,
      hasCompletions: false,
      hasLogging,
    },
    sessionState: { subscriptions: [], logLevel },
    serverSetLogLevel: undefined,
  });
  TestBed.configureTestingModule({ providers: ipc.providers });
  const fixture = TestBed.createComponent(LogLevel);
  fixture.componentRef.setInput("serverId", WEATHER);
  await settle(fixture);
  return { ipc, fixture, page: fixture.nativeElement as HTMLElement };
}

describe("LogLevel", () => {
  it("sends the chosen level and says what the server sends", async () => {
    const { ipc, fixture, page } = await show(true);
    expect(textOf(page)).toContain("Not set in this session.");

    await choose(fixture, page, "Log level", "warning");

    expect(ipc.calls).toContainEqual({
      command: "serverSetLogLevel",
      args: [WEATHER, "warning"],
    });
    expect(textOf(page)).toContain("The server sends warning and above.");
  });

  it("does not offer the server default once a level is set", async () => {
    const { fixture, page } = await show(true, "info");

    await expect(choose(fixture, page, "Log level", "server default")).rejects.toThrow(
      'option "server default" is disabled',
    );
  });

  it("shows nothing for a server without logging", async () => {
    const { page } = await show(false);

    expect(textOf(page)).toBe("");
  });
});
