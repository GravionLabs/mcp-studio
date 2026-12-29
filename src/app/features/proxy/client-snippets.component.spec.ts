import { TestBed } from "@angular/core/testing";
import { afterEach, describe, expect, it, vi } from "vitest";
import { button, choose, settle, textOf } from "../../../testing/screen";
import { ClientSnippets } from "./client-snippets";

async function render() {
  const writeText = vi.fn((_text: string) => Promise.resolve());
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  const fixture = TestBed.createComponent(ClientSnippets);
  fixture.componentRef.setInput("target", { kind: "server", name: "Weather" });
  fixture.componentRef.setInput("transport", "stdio");
  fixture.componentRef.setInput("proxyBinary", "/opt/mcp-studio-proxy");
  fixture.componentRef.setInput("url", null);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const tabs = () => Array.from(page.querySelectorAll<HTMLElement>("[role=tab]"));
  const selected = () =>
    textOf(tabs().find((tab) => tab.getAttribute("aria-selected") === "true")!);
  const shown = () => Array.from(page.querySelectorAll("pre")).map((pre) => pre.textContent);
  const copy = async () => {
    button(page, "Copy").click();
    await settle(fixture);
    return writeText.mock.lastCall?.[0];
  };
  return { fixture, page, tabs, selected, shown, copy };
}

describe("ClientSnippets", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("copies exactly the text of the chosen tab", async () => {
    const { fixture, tabs, selected, shown, copy } = await render();
    expect(selected()).toBe("Claude Code (command)");
    expect([await copy()]).toEqual(shown());

    tabs()[1]!.click();
    await settle(fixture);

    expect(selected()).toBe("Claude Code (.mcp.json)");
    expect(shown()).toHaveLength(1);
    expect(shown()[0]).toContain('"mcpServers"');
    expect([await copy()]).toEqual(shown());
  });

  it("shows the first tab of another chosen client and copies its text", async () => {
    const { fixture, page, tabs, selected, shown, copy } = await render();
    tabs()[2]!.click();
    await settle(fixture);

    await choose(fixture, page, "Client", "GitHub Copilot");

    expect(tabs().map((tab) => textOf(tab))).toEqual([
      "VS Code (.vscode/mcp.json)",
      "Copilot CLI (mcp-config.json)",
    ]);
    expect(selected()).toBe("VS Code (.vscode/mcp.json)");
    expect(shown()[0]).toContain('"servers"');
    expect([await copy()]).toEqual(shown());
  });
});
