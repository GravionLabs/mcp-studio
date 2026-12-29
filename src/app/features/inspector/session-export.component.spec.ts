import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import type { CannedAnswers } from "../../../testing/fake-ipc";
import { button, choose as pick, settle, textOf, type } from "../../../testing/screen";
import { FileDialogService } from "../../core/file-dialog.service";
import { ServersStore } from "../servers/servers.store";
import { PREVIEW_DELAY_MS, SessionExport } from "./session-export";

const session = (id: string, startedAt: number, endedAt: number | null) => ({
  id,
  origin: "studio",
  startedAt,
  endedAt,
  messages: 3,
});

const answers: CannedAnswers = {
  sessionExportRules: { patterns: [], paths: [] },
  sessionList: [session("new", 5000, null), session("old", 1000, 2000)],
  sessionExportPreview: {
    masked: { secrets: 2, headers: 1, bearerTokens: 0, namedValues: 0 },
    messages: 3,
    lastMessageId: 9,
    open: true,
    patterns: [],
    paths: [],
    sample: null,
  },
  sessionExport: { secrets: 2, headers: 1, bearerTokens: 0, namedValues: 0 },
};

async function open(path: string | null | Promise<string>, canned: CannedAnswers = answers) {
  const ipc = fakeIpc(canned);
  const server = { id: "srv", name: "Weather" };
  const other = { id: "other", name: "Shop" };
  TestBed.configureTestingModule({
    providers: [
      ...ipc.providers,
      { provide: FileDialogService, useValue: { pickSavePath: () => Promise.resolve(path) } },
      {
        provide: ServersStore,
        useValue: { servers: () => [server, other], byId: () => new Map([["srv", server]]) },
      },
    ],
  });
  const fixture = TestBed.createComponent(SessionExport);
  let closed = 0;
  fixture.componentInstance.closed.subscribe(() => closed++);
  await settle(fixture);
  // The dialog is in an overlay outside the component.
  const page = document.querySelector<HTMLElement>("[role=dialog]")!;
  const choose = async (index: number) => {
    page.querySelectorAll<HTMLInputElement>("input[type=radio]")[index]?.click();
    await settle(fixture);
  };
  const press = async (label: string) => {
    button(page, label).click();
    await settle(fixture);
  };
  const written = () => ipc.calls.filter((call) => call.command === "sessionExport");
  return { fixture, ipc, page, choose, press, written, closed: () => closed };
}

describe("SessionExport", () => {
  it("offers the sessions in the order of the core, newest first", async () => {
    const { page, ipc } = await open(null);

    const rows = Array.from(page.querySelectorAll(".session"), textOf);
    expect(rows).toHaveLength(2);
    expect(rows[0]).toContain("still open");
    expect(rows[1]).not.toContain("still open");
    expect(ipc.calls[0]).toEqual({ command: "sessionList", args: ["srv"] });
  });

  it("shows what will be masked before a file is written", async () => {
    const { page, choose, written } = await open("/tmp/s.json");
    expect((button(page, "Save file…") as HTMLButtonElement).disabled).toBe(true);
    expect(textOf(page)).toContain("Message contents can be confidential");

    await choose(0);

    expect(textOf(page)).toContain("2 values of server secrets");
    expect(textOf(page)).toContain("1 Authorization, Cookie or API key header");
    expect(textOf(page)).toContain("marked as open");
    expect(written()).toEqual([]);
  });

  it("writes the previewed messages to the chosen file", async () => {
    const { choose, press, written, closed } = await open("/tmp/s.json");
    await choose(0);

    await press("Save file…");

    expect(written()).toEqual([
      { command: "sessionExport", args: ["new", 9, "/tmp/s.json", { patterns: [], paths: [] }] },
    ]);
    expect(closed()).toBe(1);
  });

  it("writes nothing when the dialog is cancelled", async () => {
    const { choose, press, written, closed } = await open("/tmp/s.json");
    await choose(0);

    await press("Cancel");

    expect(written()).toEqual([]);
    expect(closed()).toBe(1);
  });

  it("writes nothing when the file picker is cancelled", async () => {
    const { choose, press, written, closed } = await open(null);
    await choose(0);

    await press("Save file…");

    expect(written()).toEqual([]);
    expect(closed()).toBe(0);
  });

  it("shows why a session cannot be exported", async () => {
    const { page, choose } = await open("/tmp/s.json", {
      ...answers,
      sessionExportPreview: () => {
        throw new Error("could not read the secret");
      },
    });

    await choose(0);

    expect(textOf(page)).toContain("could not read the secret");
    expect((button(page, "Save file…") as HTMLButtonElement).disabled).toBe(true);
  });

  it("ignores the preview of a session that is no longer chosen", async () => {
    const waiting = new Map<string, (preview: unknown) => void>();
    const { ipc, page, choose } = await open(null);
    const service = (ipc.providers[0] as { useValue: Record<string, unknown> }).useValue;
    service["sessionExportPreview"] = (id: string) =>
      new Promise((resolve) => waiting.set(id, resolve));
    const preview = (secrets: number) => ({
      masked: { secrets, headers: 0, bearerTokens: 0, namedValues: 0 },
      messages: 1,
      lastMessageId: 1,
      open: false,
      patterns: [],
      paths: [],
      sample: null,
    });

    await choose(0);
    await choose(1);
    waiting.get("old")?.(preview(4));
    waiting.get("new")?.(preview(7));
    await choose(1);

    expect(textOf(page)).toContain("4 values of server secrets");
    expect(textOf(page)).not.toContain("7 values");
  });

  it("writes nothing when cancelled while the file picker is open", async () => {
    let pick: (path: string) => void = () => undefined;
    const picked = new Promise<string>((resolve) => (pick = resolve));
    const { choose, press, written } = await open(picked);
    await choose(0);
    await press("Save file…");

    await press("Cancel");
    pick("/tmp/s.json");
    await press("Cancel");

    expect(written()).toEqual([]);
  });

  it.each(["Escape", "Close", "the removal of the component"])(
    "writes nothing after %s while the file picker is open",
    async (way) => {
      let pick: (path: string) => void = () => undefined;
      const picked = new Promise<string>((resolve) => (pick = resolve));
      const { fixture, page, choose, press, written } = await open(picked);
      await choose(0);
      await press("Save file…");

      if (way === "Escape") {
        page.dispatchEvent(
          new KeyboardEvent("keydown", { key: "Escape", keyCode: 27, bubbles: true }),
        );
      } else if (way === "Close") {
        page.querySelector<HTMLButtonElement>('button[aria-label="Close"]')!.click();
      } else {
        fixture.destroy();
      }
      pick("/tmp/s.json");
      await new Promise((resolve) => setTimeout(resolve));

      expect(written()).toEqual([]);
    },
  );

  it("offers the sessions of the chosen server", async () => {
    const { fixture, page, ipc } = await open(null);

    await pick(fixture, page, "Server", "Shop");

    const listed = ipc.calls.filter((call) => call.command === "sessionList");
    expect(listed.map((call) => call.args)).toEqual([["srv"], ["other"]]);
  });

  const pause = () => new Promise((resolve) => setTimeout(resolve, PREVIEW_DELAY_MS + 50));
  const input = (page: HTMLElement, label: string) =>
    page.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;
  const saveDisabled = (page: HTMLElement) =>
    (button(page, "Save file…") as HTMLButtonElement).disabled;
  const withRules = (error: string | null): CannedAnswers => ({
    ...answers,
    sessionExportRules: { patterns: ["acme"], paths: ["/a"] },
    sessionExportPreview: (_, rules) => ({
      masked: { secrets: 0, headers: 0, bearerTokens: 0, namedValues: 0 },
      messages: 3,
      lastMessageId: 9,
      open: false,
      patterns: rules.patterns.map((value) => ({ hits: value.length, error })),
      paths: rules.paths.map(() => ({ hits: 1, error: null })),
      sample: `{"who": "masked for ${rules.patterns.join()}"}`,
    }),
  });

  it("starts with the rules of the last export and writes with them", async () => {
    const { page, choose, press, written } = await open("/tmp/s.json", withRules(null));
    expect(input(page, "Pattern 1").value).toBe("acme");
    expect(input(page, "Path 1").value).toBe("/a");

    await choose(0);

    expect(textOf(page)).toContain("4 hits");
    expect(textOf(page)).toContain("1 hit");
    expect(textOf(page)).toContain("masked for acme");

    await press("Save file…");

    expect(written()[0]?.args[3]).toEqual({ patterns: ["acme"], paths: ["/a"] });
  });

  it("makes the preview again after a change and blocks the export until then", async () => {
    const { page, choose, press, ipc } = await open("/tmp/s.json", withRules(null));
    await choose(0);
    await press("Add pattern");

    type(input(page, "Pattern 2"), "host");
    await Promise.resolve();
    expect(saveDisabled(page)).toBe(true);

    await pause();
    await choose(0);

    expect(saveDisabled(page)).toBe(false);
    const previews = ipc.calls.filter((call) => call.command === "sessionExportPreview");
    expect(previews.at(-1)?.args[1]).toEqual({ patterns: ["acme", "host"], paths: ["/a"] });
    expect(textOf(page)).toContain("masked for acme,host");
  });

  it("removes a rule", async () => {
    const { page, choose, press, written } = await open("/tmp/s.json", withRules(null));
    await choose(0);

    page.querySelector<HTMLButtonElement>('button[aria-label="Remove path 1"]')?.click();
    await pause();
    await choose(0);
    await press("Save file…");

    expect(written()[0]?.args[3]).toEqual({ patterns: ["acme"], paths: [] });
  });

  it("shows an invalid pattern at its field and does not export", async () => {
    const { page, choose } = await open("/tmp/s.json", withRules("unclosed group"));

    await choose(0);

    const fieldset = input(page, "Pattern 1").closest("hx-fieldset")!;
    expect(textOf(fieldset)).toContain("unclosed group");
    expect(input(page, "Pattern 1").getAttribute("aria-invalid")).toBe("true");
    const describedBy = input(page, "Pattern 1").getAttribute("aria-describedby")!;
    expect(textOf(document.getElementById(describedBy)!)).toContain("unclosed group");
    expect(saveDisabled(page)).toBe(true);
  });

  it("previews nothing when the remembered rules cannot be loaded", async () => {
    const { page, choose, ipc } = await open("/tmp/s.json", {
      ...answers,
      sessionExportRules: () => {
        throw new Error("the settings cannot be read");
      },
    });

    await choose(0);

    expect(saveDisabled(page)).toBe(true);
    expect(textOf(page)).toContain("the settings cannot be read");
    expect(ipc.calls.map((call) => call.command)).not.toContain("sessionExportPreview");
  });
});
