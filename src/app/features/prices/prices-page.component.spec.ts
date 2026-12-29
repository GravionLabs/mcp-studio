import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import type { Price } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { KEY_VALUE_STORE } from "../../core/storage";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle, textOf, type } from "../../../testing/screen";
import { PricesPage } from "./prices-page";

const STORED: Price = {
  model: "m",
  inputPerMtok: 3,
  outputPerMtok: 15,
  cacheReadPerMtok: null,
  cacheWritePerMtok: null,
  currency: "USD",
};

async function show(prices: Price[] = []) {
  const confirm = vi.fn(async () => false);
  const ipc = fakeIpc({
    priceList: prices,
    priceSet: (price) => price,
    tokenCountingStatus: { model: "claude", hasKey: false },
  });
  TestBed.configureTestingModule({
    providers: [
      provideRouter([]),
      { provide: KEY_VALUE_STORE, useValue: { get: () => null, set: () => undefined } },
      { provide: DialogService, useValue: { confirm } },
      ...ipc.providers,
    ],
  });
  const fixture = TestBed.createComponent(PricesPage);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  // By the whole name: the label of the counting field also starts with "Model".
  const input = (name: string) => page.querySelector<HTMLInputElement>(`[aria-label="${name}"]`)!;
  const enter = async (name: string, text: string) => {
    type(input(name), text);
    await settle(fixture);
  };
  const press = async (label: string) => {
    button(page, label).click();
    await settle(fixture);
  };
  return { ipc, page, confirm, input, enter, press };
}

/** The text that describes a field, which is where its error is. */
function description(input: HTMLInputElement): string {
  const ids = input.getAttribute("aria-describedby")?.split(" ") ?? [];
  return ids.map((id) => textOf(document.getElementById(id)!)).join(" ");
}

describe("PricesPage", () => {
  it("stores a price exactly as typed, with a decimal point", async () => {
    const { ipc, enter, press } = await show();
    await enter("Model", "m");
    await enter("Input price of m", "0.000000123456789");
    await enter("Output price of m", "15.10");

    await press("Add");

    expect(ipc.calls).toContainEqual({
      command: "priceSet",
      args: [{ ...STORED, inputPerMtok: 0.000000123456789, outputPerMtok: 15.1 }],
    });
  });

  it("shows an invalid price at its field until it is changed", async () => {
    const { ipc, page, input, enter, press } = await show();
    await enter("Model", "m");
    await enter("Input price of m", "1,5");
    await enter("Output price of m", "2");

    await press("Add");

    const wrong = input("Input price of m");
    expect(wrong.getAttribute("aria-invalid")).toBe("true");
    expect(description(wrong)).toBe("Input price must be a number of zero or more");
    expect(input("Output price of m").hasAttribute("aria-invalid")).toBe(false);
    expect(ipc.calls.map((call) => call.command)).not.toContain("priceSet");

    await enter("Input price of m", "1.5");

    expect(wrong.hasAttribute("aria-invalid")).toBe(false);
    expect(textOf(page)).not.toContain("must be a number");
  });

  it("asks before it deletes a stored price", async () => {
    const { ipc, confirm, press } = await show([STORED]);

    await press("Delete");

    expect(confirm).toHaveBeenCalledWith("Delete the price of m?", {
      confirmLabel: "Delete",
      danger: true,
    });
    expect(ipc.calls.map((call) => call.command)).not.toContain("priceRemove");
  });
});
