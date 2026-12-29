import { Component } from "@angular/core";
import { TestBed } from "@angular/core/testing";
import { Router, RouterOutlet, provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, errorOf, field, settle, textOf, type } from "../../../testing/screen";
import { App } from "../../app";
import { routes } from "../../app.routes";
import type { McpRegistryServer } from "../../core/bindings";
import { IpcError } from "../../core/ipc-error";
import { McpRegistryPage } from "./mcp-registry-page";
import { SEARCH_PAUSE_MS } from "./mcp-registry.store";

const server = (over: Partial<McpRegistryServer> = {}): McpRegistryServer => ({
  name: "io.github.acme/weather",
  title: "Acme Weather",
  description: "Forecasts",
  version: "2.1.0",
  packages: [
    {
      registryType: "npm",
      identifier: "@acme/weather",
      version: "2.1.0",
      transport: "stdio",
      draft: {
        input: {
          name: "Acme Weather",
          transport: "stdio",
          command: "npx",
          args: ["-y", "@acme/weather@2.1.0", "<city>"],
          env: { API_KEY: "" },
          cwd: null,
          url: null,
          headers: {},
          tags: [],
        },
        secretEnv: ["API_KEY"],
        secretHeaders: [],
        missingArgs: [{ name: "city", secret: false }],
        missingEnv: [{ name: "API_KEY", pattern: null }],
        missingUrl: [],
        missingHeaders: [],
      },
      blocked: null,
    },
  ],
  remotes: [
    {
      transport: "streamable-http",
      url: "https://{tenant}.acme.example/mcp",
      draft: {
        input: {
          name: "Acme Weather",
          transport: "http",
          command: null,
          args: [],
          env: {},
          cwd: null,
          url: "https://<tenant>.acme.example/mcp",
          headers: { Authorization: "", "X-Units": "celsius" },
          tags: [],
        },
        secretEnv: [],
        secretHeaders: ["Authorization"],
        missingArgs: [],
        missingEnv: [],
        missingUrl: [{ name: "tenant", secret: false }],
        missingHeaders: [{ name: "Authorization", pattern: "Bearer <token>", required: true }],
      },
      blocked: null,
    },
  ],
  repositoryUrl: "https://github.com/acme/weather",
  deprecated: false,
  statusMessage: null,
  ...over,
});

const OFFICIAL = "https://registry.modelcontextprotocol.io";

const commands = (ipc: { calls: { command: string }[] }) =>
  ipc.calls.map((call) => call.command).filter((command) => command !== "mcpRegistryAddress");

async function open(canned: CannedAnswers) {
  const ipc = fakeIpc({ mcpRegistryAddress: OFFICIAL, ...canned });
  TestBed.configureTestingModule({ providers: [...ipc.providers] });
  const fixture = TestBed.createComponent(McpRegistryPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const press = async (element: HTMLElement) => {
    element.click();
    await settle(fixture);
  };
  const entry = () => page.querySelector(".entry") as HTMLElement;
  return { ipc, page, press, entry };
}

const listing = (...servers: McpRegistryServer[]): CannedAnswers => ({
  mcpRegistryList: { servers, nextCursor: null },
});

describe("Browse registry", () => {
  it("names the stored registry it shows", async () => {
    const { page } = await open({
      ...listing(server()),
      mcpRegistryAddress: "https://registry.acme.example/mcp",
    });

    expect(textOf(page.querySelector(".registry")!)).toContain(
      "at https://registry.acme.example/mcp, each",
    );
  });

  it("shows the detail of a server without a further request", async () => {
    const { ipc, page, press, entry } = await open(listing(server()));
    expect(textOf(entry())).toContain("Forecasts");

    await press(entry());

    const detail = textOf(page.querySelector(".detail")!);
    for (const text of [
      "Acme Weather",
      "io.github.acme/weather",
      "Forecasts",
      "Version 2.1.0",
      "npm · @acme/weather · 2.1.0 · stdio",
      "streamable-http · https://{tenant}.acme.example/mcp",
      "https://github.com/acme/weather",
    ]) {
      expect(detail).toContain(text);
    }
    expect(detail).not.toContain("deprecated");
    expect(commands(ipc)).toEqual(["mcpRegistryList"]);
  });

  it("marks a deprecated server and shows its status message", async () => {
    const old = server({ deprecated: true, statusMessage: "Use acme/climate instead" });
    const { page, press, entry } = await open(listing(old));
    expect(textOf(entry())).toContain("deprecated");

    await press(entry());

    expect(textOf(page.querySelector(".deprecated")!)).toBe("deprecated Use acme/climate instead");
  });

  it("copes with a server without title, packages, remotes and repository", async () => {
    const bare = server({ title: null, packages: [], remotes: [], repositoryUrl: null });
    const { page, press, entry } = await open(listing(bare));

    await press(entry());

    expect(page.querySelector("h3")?.textContent).toBe("io.github.acme/weather");
    expect(textOf(page.querySelector(".packages")!)).toBe("None");
    expect(textOf(page.querySelector(".remotes")!)).toBe("None");
    expect(textOf(page.querySelector(".repository")!)).toBe("None");
  });

  it("shows texts of the registry as text and loads no image", async () => {
    const markup = '<img src="https://evil.example/x.png"><b>bold</b>';
    const hostile = server({ title: markup, description: markup, deprecated: true });
    const { page, press, entry } = await open(listing({ ...hostile, statusMessage: markup }));

    await press(entry());

    expect(page.querySelector("img, b, a")).toBeNull();
    expect(page.querySelector("h3")?.textContent).toBe(markup);
  });

  it("opens an https repository link in the browser", async () => {
    const { ipc, page, press, entry } = await open({
      ...listing(server()),
      mcpRegistryOpenLink: undefined,
    });
    await press(entry());

    await press(button(page, "https://github.com/acme/weather"));

    expect(ipc.calls.at(-1)).toEqual({
      command: "mcpRegistryOpenLink",
      args: ["https://github.com/acme/weather"],
    });
  });

  it.each(["http://github.com/a/b", "javascript:alert(1)", "file:///etc/passwd"])(
    "shows %s without a way to open it",
    async (url) => {
      const { page, press, entry } = await open(listing(server({ repositoryUrl: url })));

      await press(entry());

      const repository = page.querySelector(".repository")!;
      expect(textOf(repository)).toBe(url);
      expect(repository.querySelector("button, a")).toBeNull();
    },
  );

  it.each([
    "no connection",
    "no answer within 10 seconds",
    "it answered HTTP 500",
    "the answer is not valid JSON",
    "the answer is larger than 10 MB",
  ])("says why it failed and offers to try again: %s", async (detail) => {
    let fail = true;
    const { page, press } = await open({
      mcpRegistryList: () => {
        if (fail) throw new IpcError("mcp_registry_list", detail);
        return { servers: [server()], nextCursor: null };
      },
    });
    const alerts = page.querySelectorAll('[role="alert"]');
    expect(alerts).toHaveLength(1);
    expect(textOf(alerts[0])).toContain(`The MCP Registry could not be read: ${detail}.`);
    expect(textOf(page)).not.toContain("Loading");

    fail = false;
    await press(button(page, "Try again"));

    expect(page.querySelector('[role="alert"]')).toBeNull();
    expect(page.querySelectorAll(".entry")).toHaveLength(1);
  });

  it("says that no server was found only after an answer said so", async () => {
    const { page } = await open(listing());
    expect(textOf(page)).toContain("No server found.");

    const input = page.querySelector("input")!;
    for (const value of ["ab", "abc"]) {
      input.value = value;
      input.dispatchEvent(new Event("input"));
    }
    TestBed.tick();

    // The search for "abc" has not gone out yet.
    expect(textOf(page)).not.toContain("No server found.");
  });

  it("asks again from the empty list", async () => {
    const { ipc, page, press } = await open(listing());

    await press(button(page.querySelector("hx-empty-state")!, "Try again"));

    expect(commands(ipc)).toEqual(["mcpRegistryList", "mcpRegistryList"]);
  });

  it("offers to clear a search that found nothing", async () => {
    const { ipc, page, press } = await open(listing());
    type(page.querySelector("input")!, "abc");
    await new Promise((resolve) => setTimeout(resolve, SEARCH_PAUSE_MS + 50));
    await settle(TestBed.getLastFixture());

    await press(button(page.querySelector("hx-empty-state")!, "Clear search"));
    await new Promise((resolve) => setTimeout(resolve, SEARCH_PAUSE_MS + 50));

    expect(page.querySelector("input")!.value).toBe("");
    expect(ipc.calls.at(-1)?.args).toEqual([null, null]);
  });

  it("says that three characters are needed", async () => {
    const { page } = await open(listing(server()));
    const input = page.querySelector("input")!;

    input.value = "ab";
    input.dispatchEvent(new Event("input"));
    await new Promise((resolve) => setTimeout(resolve));
    TestBed.tick();

    expect(textOf(page)).toContain("Type at least 3 characters to search.");
    expect(textOf(page)).not.toContain("No server found.");
  });

  it("offers further pages while there is a cursor", async () => {
    const { ipc, page, press } = await open({
      mcpRegistryList: (_search, cursor) =>
        cursor
          ? { servers: [server({ name: "b" })], nextCursor: null }
          : { servers: [server({ name: "a" })], nextCursor: "next" },
    });

    await press(button(page, "Load more"));

    expect(ipc.calls.at(-1)?.args).toEqual([null, "next"]);
    expect(page.querySelectorAll(".entry")).toHaveLength(2);
    expect(textOf(page)).not.toContain("Load more");
  });
});

describe("Add", () => {
  @Component({ imports: [RouterOutlet], template: "<router-outlet />" })
  class Shell {}

  async function browse(canned: CannedAnswers) {
    const ipc = fakeIpc({ mcpRegistryAddress: OFFICIAL, ...canned });
    TestBed.configureTestingModule({ providers: [provideRouter(routes), ...ipc.providers] });
    const fixture = TestBed.createComponent(Shell);
    const page = fixture.nativeElement as HTMLElement;
    const goTo = async (url: string) => {
      await TestBed.inject(Router).navigateByUrl(url);
      await settle(fixture);
    };
    const press = async (element: HTMLElement) => {
      element.click();
      await settle(fixture);
    };
    await goTo("/servers/registry");
    await press(page.querySelector<HTMLElement>(".entry")!);
    return { ipc, page, goTo, press };
  }

  const changes = (ipc: { calls: { command: string }[] }) =>
    ipc.calls
      .map((call) => call.command)
      .filter((name) => /secretSet|serverAdd|Connect/.test(name));

  it("opens the filled form and saves only what the user completed there", async () => {
    const { ipc, page, press } = await browse({
      ...listing(server()),
      secretSet: undefined,
      serverAdd: (input) => ({ ...input, id: "new", createdAt: 0, updatedAt: 0 }),
    });

    await press(button(page, "Add"));

    expect(TestBed.inject(Router).url).toBe("/servers/new");
    expect(field(page, "Name").value).toBe("Acme Weather");
    expect(field(page, "Command").value).toBe("npx");
    expect(field(page, "Arguments").value).toBe("-y @acme/weather@2.1.0 <city>");
    const value = page.querySelector<HTMLInputElement>('input[aria-label^="Value, row "]')!;
    expect(value.type).toBe("password");
    expect(errorOf(page, "Arguments")).toContain("<city>");
    expect(errorOf(page, "Environment variables")).toContain("API_KEY");
    await press(button(page, "Save"));
    expect(changes(ipc)).toEqual([]);

    type(field(page, "Arguments"), "-y @acme/weather@2.1.0 Bern");
    type(value, "s3cr3t");
    await press(button(page, "Save"));

    expect(changes(ipc)).toEqual(["secretSet", "serverAdd"]);
    const saved = ipc.calls.find((call) => call.command === "serverAdd")!.args[0];
    expect(saved).toMatchObject({
      command: "npx",
      args: ["-y", "@acme/weather@2.1.0", "Bern"],
      env: { API_KEY: expect.stringMatching(/^keyring:/) },
    });
  });

  it("offers each package and each remote, and opens the form of the chosen remote", async () => {
    const { ipc, page, press } = await browse({
      ...listing(server()),
      secretSet: undefined,
      serverAdd: (input) => ({ ...input, id: "new", createdAt: 0, updatedAt: 0 }),
    });
    expect(textOf(button(page.querySelector(".packages")!, "Add"))).toBe("Add");

    await press(button(page.querySelector(".remotes")!, "Add"));

    expect(field(page, "Streamable HTTP").checked).toBe(true);
    expect(field(page, "URL").value).toBe("https://<tenant>.acme.example/mcp");
    const inputs = (label: string) =>
      Array.from(page.querySelectorAll<HTMLInputElement>(`input[aria-label^="${label}, row "]`));
    expect(inputs("Name").map((input) => input.value)).toEqual(["Authorization", "X-Units"]);
    const [token, units] = inputs("Value");
    expect([token!.type, token!.value, token!.placeholder]).toEqual([
      "password",
      "",
      "Bearer <token>",
    ]);
    expect([units!.type, units!.value]).toEqual(["text", "celsius"]);
    await press(button(page, "Save"));
    expect(changes(ipc)).toEqual([]);

    type(field(page, "URL"), "https://bern.acme.example/mcp");
    type(token!, "Bearer s3cr3t");
    await press(button(page, "Save"));

    expect(changes(ipc)).toEqual(["secretSet", "serverAdd"]);
    const saved = ipc.calls.find((call) => call.command === "serverAdd")!.args[0];
    expect(saved).toMatchObject({
      transport: "http",
      url: "https://bern.acme.example/mcp",
      headers: { Authorization: expect.stringMatching(/^keyring:/), "X-Units": "celsius" },
    });
  });

  it("leaves the form of New server empty after it was cancelled", async () => {
    const { ipc, page, goTo, press } = await browse(listing(server()));
    await press(button(page, "Add"));
    await press(button(page, "Cancel"));

    await goTo("/servers/new");

    expect(field(page, "Name").value).toBe("");
    expect(field(page, "Command").value).toBe("");
    expect(field(page, "Arguments").value).toBe("");
    expect(page.querySelector('input[aria-label^="Value, row "]')).toBeNull();
    expect(errorOf(page, "Name")).toBe("");
    expect(errorOf(page, "Command")).toBe("");
    expect(changes(ipc)).toEqual([]);
  });

  it("is off with the reason beside it", async () => {
    const [pack] = server().packages;
    const blocked = { ...pack!, draft: null, blocked: "the entry has a checksum" };
    const [remote] = server().remotes;
    const sse = { ...remote!, draft: null, blocked: "legacy SSE transport is not supported" };
    const { page } = await browse(listing(server({ packages: [blocked], remotes: [sse] })));

    for (const [list, reason] of [
      [".packages", "Off: the entry has a checksum."],
      [".remotes", "Off: legacy SSE transport is not supported."],
    ] as const) {
      const add = button(page.querySelector(list)!, "Add");
      expect(add.hasAttribute("disabled")).toBe(true);
      const described = page.querySelector(`#${add.getAttribute("aria-describedby")}`)!;
      expect(textOf(described)).toBe(reason);
    }
  });
});

describe("the MCP Registry before its page is opened", () => {
  it("is not asked by the shell, the sidebar or the start page", async () => {
    const ipc = fakeIpc({});
    TestBed.configureTestingModule({ providers: [provideRouter(routes), ...ipc.providers] });
    const fixture = TestBed.createComponent(App);
    await TestBed.inject((await import("@angular/router")).Router).navigateByUrl("/");
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;

    // The shell, the sidebar and the start page are there and did ask the backend.
    expect(page.querySelector("app-welcome")).not.toBeNull();
    expect(ipc.calls.map((call) => call.command)).toContain("serverList");
    expect(page.querySelectorAll('a[href="/servers/registry"]').length).toBeGreaterThan(1);
    expect(ipc.calls.filter((call) => call.command.startsWith("mcpRegistry"))).toEqual([]);
  });
});
