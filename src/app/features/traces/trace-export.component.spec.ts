import { TestBed } from "@angular/core/testing";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, field, settle, textOf, type } from "../../../testing/screen";
import type { ExportConfig } from "../../core/bindings";
import { IpcError } from "../../core/ipc-error";
import { ToastService } from "../../core/toast.service";
import { TraceExport } from "./trace-export";

const stored: ExportConfig = {
  enabled: false,
  endpoint: "http://localhost:4318",
  headers: { authorization: "keyring:old-secret" },
};

async function render(save: (config: ExportConfig) => Promise<ExportConfig>) {
  const ipc = fakeIpc({
    traceExportConfig: stored,
    traceExportStatus: { lastAttemptAt: null, lastSuccessAt: null, lastError: null, exported: 0 },
    traceExportSetConfig: save,
  });
  TestBed.configureTestingModule({ providers: ipc.providers });
  const fixture = TestBed.createComponent(TraceExport);
  await settle(fixture);
  const page = fixture.nativeElement as HTMLElement;
  const submit = async () => {
    button(page, "Save").click();
    await settle(fixture);
  };
  return { fixture, ipc, page, submit };
}

/** The error a screen reader hears with the element, by its description. */
function described(element: Element): string {
  const ids = element.getAttribute("aria-describedby")?.split(" ") ?? [];
  return ids.map((id) => textOf(element.ownerDocument.getElementById(id)!)).join(" ");
}

describe("the trace export form", () => {
  it("saves the changed endpoint and keeps the stored header value", async () => {
    const { fixture, ipc, page, submit } = await render((config) => Promise.resolve(config));

    type(field(page, "Collector endpoint"), "http://collector:4318");
    await settle(fixture);
    await submit();

    expect(ipc.calls.find((call) => call.command === "traceExportSetConfig")?.args[0]).toEqual({
      enabled: false,
      endpoint: "http://collector:4318",
      headers: { authorization: "keyring:old-secret" },
    });
    expect(ipc.calls.map((call) => call.command)).not.toContain("secretSet");
  });

  it("shows a refused endpoint at its field until it is changed", async () => {
    const refusal = "the endpoint must start with http:// or https://";
    const { fixture, page, submit } = await render(() =>
      Promise.reject(new IpcError("trace_export_set_config", refusal)),
    );
    const endpoint = field(page, "Collector endpoint");

    type(endpoint, "ftp://collector");
    await settle(fixture);
    await submit();

    expect(endpoint.getAttribute("aria-invalid")).toBe("true");
    expect(described(endpoint)).toBe(refusal);
    expect(TestBed.inject(ToastService).toasts()).toEqual([]);

    type(endpoint, "http://collector");
    await settle(fixture);

    expect(endpoint.hasAttribute("aria-invalid")).toBe(false);
  });

  it("shows a refused header name at the headers", async () => {
    const refusal = '"bad name" is not a valid header name';
    const { fixture, page, submit } = await render(() =>
      Promise.reject(new IpcError("trace_export_set_config", refusal)),
    );

    type(field(page, "Collector endpoint"), "http://collector:4318");
    await settle(fixture);
    await submit();

    const headers = page.querySelector("[role=group]")!;
    expect(headers.getAttribute("aria-invalid")).toBe("true");
    expect(described(headers)).toBe(refusal);
    expect(field(page, "Collector endpoint").hasAttribute("aria-invalid")).toBe(false);
  });

  it("reports a failure that is about no field as a toast", async () => {
    const { fixture, page, submit } = await render(() => Promise.reject("keyring: locked"));

    type(field(page, "Collector endpoint"), "http://collector:4318");
    await settle(fixture);
    await submit();

    expect(TestBed.inject(ToastService).toasts()).toHaveLength(1);
    expect(page.querySelector("[aria-invalid]")).toBeNull();
  });
});
