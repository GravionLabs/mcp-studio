import type { ComponentFixture } from "@angular/core/testing";
import { TestBed } from "@angular/core/testing";
import { Router, provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { SERVERS, WEATHER } from "../../../testing/sample-data";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, field, settle, textOf, type } from "../../../testing/screen";
import type { ServerInput } from "../../core/bindings";
import { ServerForm } from "./server-form";
import { ServersStore } from "./servers.store";

const weather = SERVERS.find((s) => s.id === WEATHER)!;

/** A stored server with a value in every field of its transport. */
const local: ServerInput = {
  name: "Local",
  transport: "stdio",
  command: "npx",
  args: ["-y", "a server"],
  env: { TOKEN: "keyring:token-1", REGION: "eu" },
  cwd: "/tmp/work",
  url: null,
  headers: {},
  tags: ["team", "sample"],
  oauth: false,
  oauthClientId: null,
  oauthScopes: null,
  oauthCallbackPort: null,
  azureCredentials: false,
  roots: ["/home/me/project", "file:///srv/data"],
  protocolVersion: "2025-06-18",
};

const remote: ServerInput = {
  ...local,
  name: "Remote",
  transport: "http",
  command: null,
  args: [],
  env: {},
  cwd: null,
  url: "https://example.com/mcp",
  headers: { Authorization: "keyring:auth-1", "X-Team": "a" },
  oauth: true,
  oauthClientId: "client",
  oauthScopes: "read write",
  oauthCallbackPort: 3118,
  protocolVersion: null,
};

async function open(stored: ServerInput = weather) {
  const server = { ...weather, ...stored };
  const ipc = fakeIpc({
    serverList: [server],
    serverUpdate: (_id, input) => ({ ...server, name: input.name }),
    secretSet: null,
  });
  TestBed.configureTestingModule({
    providers: [provideRouter([{ path: "**", children: [] }]), ...ipc.providers],
  });
  await TestBed.inject(ServersStore).load();

  const fixture = TestBed.createComponent(ServerForm);
  fixture.componentRef.setInput("id", WEATHER);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const press = async (label: string) => {
    button(page, label).click();
    await settle(fixture);
  };
  const calls = (command: string) => ipc.calls.filter((c) => c.command === command);
  return { fixture, ipc, page, press, calls };
}

/** The error text of the field that holds this control or group label. */
function errorOf(page: HTMLElement, label: string): string {
  const found = Array.from(page.querySelectorAll("hx-field")).find((element) => {
    const own = element.querySelector(":scope > .hx-field-label");
    return own && textOf(own).replace(/ \*$/, "") === label;
  });
  return textOf(found!.querySelector(":scope > .hx-field-error")!);
}

async function chooseTransport(
  fixture: ComponentFixture<unknown>,
  page: HTMLElement,
  label: string,
) {
  field(page, label).click();
  await settle(fixture);
}

describe("ServerForm", () => {
  it("shows the server being edited and saves what the user changes", async () => {
    const { fixture, ipc, page, press, calls } = await open();

    expect(textOf(page.querySelector("h2")!)).toBe("Edit server");
    expect(field(page, "Name").value).toBe("Weather");
    expect(field(page, "Streamable HTTP").checked).toBe(true);
    expect(field(page, "URL").value).toBe("https://weather.example.com/mcp");
    expect(field(page, "Tags").value).toBe("team, sample");

    type(field(page, "Name"), "Forecasts");
    await choose(fixture, page, "Protocol version", "2025-06-18");
    await press("Save");

    expect(calls("serverUpdate")[0]?.args).toEqual([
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

  it.each([local, remote])(
    "saves a $transport server without a change as it was loaded",
    async (stored) => {
      const { press, calls } = await open(stored);

      await press("Save");

      expect(calls("serverUpdate")[0]?.args).toEqual([WEATHER, stored]);
      expect(calls("secretSet")).toEqual([]);
    },
  );

  it("never fills a stored secret into a field", async () => {
    const { page } = await open(local);

    const value = field(page, "Value, row 1 (TOKEN)");

    expect(value.value).toBe("");
    expect(value.type).toBe("password");
    expect(page.innerHTML).not.toContain("token-1");
  });

  it("names a missing name at its field and saves nothing", async () => {
    const { page, press, calls } = await open();
    expect(errorOf(page, "Name")).toBe("");

    type(field(page, "Name"), "");
    await press("Save");

    expect(errorOf(page, "Name")).toBe("Name is required.");
    expect(field(page, "Name").getAttribute("aria-invalid")).toBe("true");
    expect(calls("serverUpdate")).toEqual([]);
  });

  it("shows the fields of the chosen transport and keeps what the others hold", async () => {
    const { fixture, page, press, calls } = await open(local);
    const group = page.querySelector("[role=radiogroup]")!;
    const name = group.getAttribute("aria-labelledby")!;
    expect(textOf(page.querySelector(`[id="${name}"]`)!)).toBe("Transport");

    await chooseTransport(fixture, page, "Streamable HTTP");
    expect(() => field(page, "Command")).toThrow("no field");
    type(field(page, "URL"), "https://example.com/mcp");
    await chooseTransport(fixture, page, "stdio");
    expect(() => field(page, "URL")).toThrow("no field");
    await press("Save");

    expect(calls("serverUpdate")[0]?.args).toEqual([
      WEATHER,
      { ...local, url: "https://example.com/mcp" },
    ]);
  });
});
