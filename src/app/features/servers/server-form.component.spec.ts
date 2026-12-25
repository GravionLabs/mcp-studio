import { TestBed } from "@angular/core/testing";
import { Router, provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { SERVERS, WEATHER } from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, field, settle, textOf, type } from "../../../testing/screen";
import { ServerForm } from "./server-form";
import { ServersStore } from "./servers.store";

describe("ServerForm", () => {
  it("shows the server being edited and saves what the user changes", async () => {
    const weather = SERVERS.find((s) => s.id === WEATHER)!;
    const ipc = fakeIpc({
      serverList: SERVERS,
      serverUpdate: (_id, input) => ({ ...weather, name: input.name }),
    });
    TestBed.configureTestingModule({
      providers: [provideRouter([{ path: "**", children: [] }]), ...ipc.providers],
    });
    await TestBed.inject(ServersStore).load();

    const fixture = TestBed.createComponent(ServerForm);
    fixture.componentRef.setInput("id", WEATHER);
    const page = fixture.nativeElement as HTMLElement;
    await settle(fixture);

    expect(textOf(page.querySelector("h2")!)).toBe("Edit server");
    expect(field(page, "Name").value).toBe("Weather");
    expect(field(page, "Streamable HTTP").checked).toBe(true);
    expect(field(page, "URL").value).toBe("https://weather.example.com/mcp");
    expect(field(page, "Tags").value).toBe("team, sample");

    type(field(page, "Name"), "");
    button(page, "Save").click();
    await settle(fixture);
    expect(textOf(page.querySelector("[role=alert]")!)).not.toBe("");
    expect(ipc.calls.map((c) => c.command)).not.toContain("serverUpdate");

    type(field(page, "Name"), "Forecasts");
    const version = page.querySelector<HTMLSelectElement>("select")!;
    expect(version.selectedOptions[0]!.textContent?.trim()).toBe("Automatic (newest)");
    version.value = "2025-06-18";
    version.dispatchEvent(new Event("change"));
    button(page, "Save").click();
    await settle(fixture);
    expect(ipc.calls.find((c) => c.command === "serverUpdate")?.args).toEqual([
      WEATHER,
      expect.objectContaining({
        name: "Forecasts",
        url: "https://weather.example.com/mcp",
        protocolVersion: "2025-06-18",
      }),
    ]);
    expect(TestBed.inject(Router).url).toBe(`/servers/${WEATHER}`);
    expect(ipc.unanswered).toEqual([]);
  });
});
