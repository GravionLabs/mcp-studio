import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, choose, field, settle, textOf, type } from "../../../testing/screen";
import { ProvidersPage } from "./providers-page";

const SETTINGS = { openaiUrl: "https://api.openai.com", ollamaUrl: "http://localhost:11434" };

async function show() {
  const ipc = fakeIpc({
    providerStatus: { anthropicKey: true, openaiKey: true, settings: SETTINGS },
    providerSetSettings: SETTINGS,
    providerSetKey: undefined,
    ollamaModels: ["llama3.1:8b", "qwen3"],
    providerTest: { model: "qwen3", reply: "ok", usage: { inputTokens: 1, outputTokens: 1 } },
  });
  TestBed.configureTestingModule({ providers: ipc.providers });
  const fixture = TestBed.createComponent(ProvidersPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const card = (title: string) => {
    const found = Array.from(page.querySelectorAll<HTMLElement>(".card")).find(
      (element) => textOf(element.querySelector("h3")!) === title,
    );
    if (!found) throw new Error(`no card "${title}"`);
    return found;
  };
  const press = async (root: HTMLElement, label: string) => {
    button(root, label).click();
    await settle(fixture);
  };
  return { ipc, fixture, page, card, press };
}

const commands = (calls: { command: string }[]) => calls.map((call) => call.command);

describe("ProvidersPage", () => {
  it("never fills a stored key into its field", async () => {
    const { page } = await show();

    for (const label of ["Anthropic API key", "OpenAI-compatible API key"]) {
      const input = page.querySelector<HTMLInputElement>(`[aria-label="${label}"]`)!;
      expect(input.type).toBe("password");
      expect(input.value).toBe("");
      expect(input.placeholder).toBe("A key is stored; type to replace it");
    }
  });

  it.each(["Anthropic", "OpenAI-compatible endpoint"])(
    "keeps the stored key when %s is saved with an empty field",
    async (title) => {
      const { ipc, card, press } = await show();

      await press(card(title), "Save");

      expect(commands(ipc.calls)).not.toContain("providerSetKey");
    },
  );

  it("stores a typed key and empties the field", async () => {
    const { ipc, fixture, card, press } = await show();
    const input = field(card("Anthropic"), "Anthropic API key");
    type(input, "sk-ant-new");
    await settle(fixture);

    await press(card("Anthropic"), "Save");

    expect(ipc.calls).toContainEqual({
      command: "providerSetKey",
      args: ["anthropic", "sk-ant-new"],
    });
    expect(input.value).toBe("");
  });

  it("removes a key with Remove key", async () => {
    const { ipc, card, press } = await show();

    await press(card("Anthropic"), "Remove key");

    expect(ipc.calls).toContainEqual({ command: "providerSetKey", args: ["anthropic", null] });
    expect(textOf(card("Anthropic"))).not.toContain("Remove key");
    expect(button(card("Anthropic"), "Test").hasAttribute("disabled")).toBe(true);
  });

  it("offers the loaded Ollama models and tests the chosen one", async () => {
    const { ipc, fixture, card, press } = await show();
    const ollama = card("Ollama (local models)");

    await press(ollama, "Load models");
    await choose(fixture, ollama, "Model to test", "qwen3");
    await press(ollama, "Test");

    expect(ipc.calls).toContainEqual({ command: "providerTest", args: ["ollama:qwen3"] });
  });
});
