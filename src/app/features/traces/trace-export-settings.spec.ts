import { Injector } from "@angular/core";
import { describe, expect, it, vi } from "vitest";
import type { ExportConfig, ExportStatus } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { TraceExportSettings } from "./trace-export-settings";

const STATUS: ExportStatus = {
  lastAttemptAt: null,
  lastSuccessAt: null,
  lastError: null,
  exported: 0,
};

const STORED: ExportConfig = {
  enabled: false,
  endpoint: "http://localhost:4318",
  headers: { "x-team": "core", authorization: "keyring:old-secret" },
};

/** A store over a fake backend that records the order of its calls. */
function newTraceExport(config: ExportConfig = STORED) {
  const calls: string[] = [];
  const ipc = {
    traceExportConfig: vi.fn(() => Promise.resolve(config)),
    traceExportStatus: vi.fn(() => {
      calls.push("status");
      return Promise.resolve(STATUS);
    }),
    traceExportSetConfig: vi.fn((next: ExportConfig) => {
      calls.push(`config ${JSON.stringify(next.headers)}`);
      return Promise.resolve(next);
    }),
    secretSet: vi.fn((name: string, value: string) => {
      calls.push(`secret ${name}=${value}`);
      return Promise.resolve();
    }),
    traceExportNow: vi.fn(() => Promise.resolve({ ...STATUS, exported: 3, lastSuccessAt: 1 })),
  };
  const toasts = { success: vi.fn(), fail: vi.fn() };
  const settings = Injector.create({
    providers: [
      { provide: TraceExportSettings },
      { provide: TauriIpcService, useValue: ipc },
      { provide: ToastService, useValue: toasts },
    ],
  }).get(TraceExportSettings);
  return { settings, ipc, toasts, calls };
}

async function loaded(config?: ExportConfig) {
  const fakes = newTraceExport(config);
  await fakes.settings.load();
  fakes.calls.length = 0;
  return fakes;
}

describe("TraceExportSettings", () => {
  it("shows the stored config after loading, with nothing to save", async () => {
    const { settings } = await loaded();

    expect(settings.loaded()).toBe(true);
    expect(settings.enabled()).toBe(false);
    expect(settings.endpoint()).toBe("http://localhost:4318");
    expect(settings.rows()).toEqual([
      { key: "x-team", value: "core" },
      { key: "authorization", value: "", secret: true, stored: "keyring:old-secret" },
    ]);
    expect(settings.summary()).toBe("Export is off. Nothing leaves this computer.");
    expect(settings.dirty()).toBe(false);
  });

  it("is dirty after a change and clean again when it is undone", async () => {
    const { settings, ipc } = await loaded();

    settings.setEndpoint("http://collector:4318");
    expect(settings.endpoint()).toBe("http://collector:4318");
    expect(settings.dirty()).toBe(true);
    expect(ipc.traceExportSetConfig).not.toHaveBeenCalled();

    settings.setEndpoint("http://localhost:4318");
    expect(settings.dirty()).toBe(false);

    settings.setRows([...settings.rows(), { key: "x-new", value: "1" }]);
    expect(settings.dirty()).toBe(true);
  });

  it("writes new secrets, then the config, then reads the status", async () => {
    const { settings, ipc, toasts, calls } = await loaded();
    vi.spyOn(crypto, "randomUUID").mockReturnValue("0-0-0-0-new");

    settings.setEnabled(true);
    settings.setRows([
      { key: "x-team", value: "core" },
      { key: "authorization", value: "changed", secret: true, stored: "keyring:old-secret" },
      { key: "x-api-key", value: "fresh", secret: true },
    ]);
    await settings.save();

    expect(calls).toEqual([
      "secret old-secret=changed",
      "secret 0-0-0-0-new=fresh",
      `config ${JSON.stringify({
        "x-team": "core",
        authorization: "keyring:old-secret",
        "x-api-key": "keyring:0-0-0-0-new",
      })}`,
      "status",
    ]);
    expect(ipc.traceExportSetConfig).toHaveBeenCalledWith(
      expect.objectContaining({ enabled: true, endpoint: "http://localhost:4318" }),
    );
    expect(toasts.success).toHaveBeenCalledWith("Export is on");
    expect(settings.dirty()).toBe(false);
    expect(settings.exporting()).toBe(true);
    // The secret values are gone from the form; the rows show the stored references.
    expect(settings.rows().filter((row) => row.secret)).toEqual([
      { key: "authorization", value: "", secret: true, stored: "keyring:old-secret" },
      { key: "x-api-key", value: "", secret: true, stored: "keyring:0-0-0-0-new" },
    ]);
  });

  it("takes the config the backend saved, not the staged one", async () => {
    const { settings, ipc } = await loaded();
    ipc.traceExportSetConfig.mockResolvedValue({
      enabled: true,
      endpoint: "http://normalized:4318",
    });

    settings.setEndpoint("http://normalized:4318/");
    await settings.save();

    expect(settings.endpoint()).toBe("http://normalized:4318");
    expect(settings.rows()).toEqual([]);
    expect(settings.dirty()).toBe(false);
  });

  it("does not write the config when a secret cannot be stored, and keeps the staged values", async () => {
    const { settings, ipc } = await loaded();
    ipc.secretSet.mockRejectedValue("keyring locked");
    const rows = [{ key: "x-api-key", value: "fresh", secret: true }];

    settings.setRows(rows);
    await expect(settings.save()).rejects.toThrow(
      "Could not save the export settings: keyring locked",
    );

    expect(ipc.traceExportSetConfig).not.toHaveBeenCalled();
    expect(settings.rows()).toEqual(rows);
    expect(settings.dirty()).toBe(true);
    expect(settings.busy()).toBe(false);
  });

  it("keeps the staged values when the config cannot be saved", async () => {
    const { settings, ipc, toasts } = await loaded();
    ipc.traceExportSetConfig.mockRejectedValue(new Error("invalid endpoint"));

    settings.setEnabled(true);
    settings.setEndpoint("nope");
    await expect(settings.save()).rejects.toThrow(
      "Could not save the export settings: invalid endpoint",
    );

    expect(settings.enabled()).toBe(true);
    expect(settings.endpoint()).toBe("nope");
    expect(settings.dirty()).toBe(true);
    expect(toasts.success).not.toHaveBeenCalled();
  });

  it("saves nothing before the config is loaded", async () => {
    const { settings, ipc, toasts } = newTraceExport();
    ipc.traceExportConfig.mockRejectedValue("broken");

    await settings.load();
    settings.setEnabled(true);
    await settings.save();

    expect(toasts.fail).toHaveBeenCalledWith("Could not load the export settings", "broken");
    expect(settings.dirty()).toBe(false);
    expect(ipc.traceExportSetConfig).not.toHaveBeenCalled();
  });

  it("keeps staged values when a second view loads again", async () => {
    const { settings } = await loaded();

    settings.setEndpoint("http://collector:4318");
    await settings.load();

    expect(settings.endpoint()).toBe("http://collector:4318");
    expect(settings.dirty()).toBe(true);
  });

  it("exports now and shows the new status", async () => {
    const { settings, ipc } = await loaded({ ...STORED, enabled: true });

    await settings.exportNow();

    expect(ipc.traceExportNow).toHaveBeenCalledOnce();
    expect(settings.status().exported).toBe(3);
    expect(settings.summary()).toContain("Sent 3 spans");
  });
});
