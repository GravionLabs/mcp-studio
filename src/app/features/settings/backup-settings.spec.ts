import type { TemplateRef } from "@angular/core";
import { Injector } from "@angular/core";
import type { HxSettingItem } from "@gravionlabs/helix-app";
import { HxSettingsRegistry, hxFilterSettings } from "@gravionlabs/helix-app";
import { describe, expect, it, vi } from "vitest";
import type { WorkspaceChanges } from "../../core/bindings";
import { FileDialogService } from "../../core/file-dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { TraceExportSettings } from "../traces/trace-export-settings";
import { BackupSettings } from "./backup-settings";
import type { McpRegistrySettings } from "./mcp-registry-settings";
import type { RetentionSettings } from "./retention-settings";
import {
  SETTINGS_GROUP_DATA,
  SETTINGS_PAGE_BACKUP,
  registerStudioSettings,
} from "./settings-pages";

const PATH = "/tmp/workspace.json";
const preview: WorkspaceChanges = {
  tables: [],
  missingSecrets: [{ name: "token", usedBy: ["server GitHub"] }],
};
const result: WorkspaceChanges = {
  tables: [],
  missingSecrets: [{ name: "key", usedBy: ["environment Staging"] }],
};
const template = {} as TemplateRef<unknown>;

/** Registers the pages over a Backup store with fake services. */
function open() {
  const ipc = {
    workspaceExport: vi.fn(() => Promise.resolve()),
    workspacePreview: vi.fn(() => Promise.resolve(preview)),
    workspaceImport: vi.fn(() => Promise.resolve(result)),
  };
  const files = {
    pickSavePath: vi.fn((): Promise<string | null> => Promise.resolve(PATH)),
    pickOpenPath: vi.fn((): Promise<string | null> => Promise.resolve(PATH)),
  };
  const toasts = { info: vi.fn(), fail: vi.fn() };
  const injector = Injector.create({
    providers: [
      { provide: BackupSettings },
      { provide: TraceExportSettings },
      { provide: HxSettingsRegistry },
      { provide: TauriIpcService, useValue: ipc },
      { provide: FileDialogService, useValue: files },
      { provide: ToastService, useValue: toasts },
    ],
  });
  const backup = injector.get(BackupSettings);
  const registry = injector.get(HxSettingsRegistry);
  registerStudioSettings(registry, {
    commands: [],
    retention: {} as RetentionSettings,
    backup,
    backupPreview: template,
    traceExport: injector.get(TraceExportSettings),
    traceExportHeaders: template,
    mcpRegistry: {
      address: () => null,
      busy: () => false,
      dirty: () => false,
    } as unknown as McpRegistrySettings,
    hasEmptyNumberField: () => false,
  });
  return { backup, registry, ipc, files, toasts };
}

function items(registry: HxSettingsRegistry): readonly HxSettingItem[] {
  return registry.resolve(SETTINGS_PAGE_BACKUP)?.sections()[0]?.items ?? [];
}

function action(registry: HxSettingsRegistry, id: string) {
  const found = items(registry).find((item) => item.id === id);
  if (found?.kind !== "action") throw new Error(`no action item ${id}`);
  return found;
}

const save = (registry: HxSettingsRegistry) => action(registry, "save-workspace");
const choose = (registry: HxSettingsRegistry) => action(registry, "import-workspace");

describe("Backup page", () => {
  it("is in the data group with two actions and the preview as a custom item", () => {
    const { registry } = open();

    const page = registry.resolve(SETTINGS_PAGE_BACKUP);

    expect(page).toMatchObject({ title: "Backup", group: SETTINGS_GROUP_DATA, order: 30 });
    expect(page?.sections()[0]?.title).toBe("Workspace");
    expect(items(registry).map((item) => item.kind)).toEqual(["action", "action", "custom"]);
    expect(items(registry)[2]).toMatchObject({
      keywords: ["import", "preview", "secrets"],
      template,
    });
  });

  it.each(["import", "preview", "secrets"])("is found by searching %j", (query) => {
    const { registry } = open();

    const found = hxFilterSettings(registry.groups(), query).flatMap((group) => group.pages);

    expect(found.map((page) => page.id)).toContain(SETTINGS_PAGE_BACKUP);
  });

  it("saves the workspace to the picked path", async () => {
    const { registry, ipc, files, toasts } = open();

    await save(registry).run();

    expect(files.pickSavePath).toHaveBeenCalledWith("mcp-studio-workspace.json");
    expect(ipc.workspaceExport).toHaveBeenCalledExactlyOnceWith(PATH);
    expect(toasts.info).toHaveBeenCalledWith(
      "Workspace saved. The file names secrets but holds none of their values.",
    );
  });

  it("saves nothing when the save dialog is cancelled", async () => {
    const { registry, ipc, files } = open();
    files.pickSavePath.mockResolvedValue(null);

    await save(registry).run();

    expect(ipc.workspaceExport).not.toHaveBeenCalled();
  });

  it("disables both actions while busy and reports a failed save", async () => {
    const { registry, ipc, toasts } = open();
    let fail: (reason: string) => void = () => {};
    ipc.workspaceExport.mockReturnValue(
      new Promise<void>((_, reject) => {
        fail = reject;
      }),
    );

    const running = save(registry).run();
    await vi.waitFor(() => expect(ipc.workspaceExport).toHaveBeenCalled());

    expect(save(registry).disabled?.()).toBe(true);
    expect(choose(registry).disabled?.()).toBe(true);

    fail("disk full");
    await running;

    expect(save(registry).disabled?.()).toBe(false);
    expect(choose(registry).disabled?.()).toBe(false);
    expect(toasts.fail).toHaveBeenCalledWith("Could not save the workspace", "disk full");
  });

  it("shows a preview for the chosen file without importing it", async () => {
    const { registry, backup, ipc } = open();

    await choose(registry).run();

    expect(ipc.workspacePreview).toHaveBeenCalledExactlyOnceWith(PATH);
    expect(backup.pending()).toEqual({ path: PATH, changes: preview });
    expect(ipc.workspaceImport).not.toHaveBeenCalled();
  });

  it("does nothing when the open dialog is cancelled", async () => {
    const { registry, backup, ipc, files } = open();
    files.pickOpenPath.mockResolvedValue(null);

    await choose(registry).run();

    expect(ipc.workspacePreview).not.toHaveBeenCalled();
    expect(backup.pending()).toBeNull();
  });

  it("drops the preview when the file cannot be read", async () => {
    const { registry, backup, ipc, toasts } = open();
    await choose(registry).run();
    ipc.workspacePreview.mockRejectedValue("not a workspace");

    await choose(registry).run();

    expect(backup.pending()).toBeNull();
    expect(toasts.fail).toHaveBeenCalledWith(
      "Could not read the workspace file",
      "not a workspace",
    );
  });

  it("imports, clears the preview and keeps the missing secrets", async () => {
    const { registry, backup, ipc, toasts } = open();
    await choose(registry).run();

    await backup.applyImport();

    expect(ipc.workspaceImport).toHaveBeenCalledExactlyOnceWith(PATH);
    expect(backup.pending()).toBeNull();
    expect(backup.imported()).toEqual(result);
    expect(toasts.info).toHaveBeenCalledWith("Workspace imported.");
  });

  it("clears the previous result when another file is chosen", async () => {
    const { registry, backup } = open();
    await choose(registry).run();
    await backup.applyImport();

    await choose(registry).run();

    expect(backup.imported()).toBeNull();
  });

  it("keeps the preview when the import fails", async () => {
    const { registry, backup, ipc, toasts } = open();
    ipc.workspaceImport.mockRejectedValue("locked");
    await choose(registry).run();

    await backup.applyImport();

    expect(backup.pending()).not.toBeNull();
    expect(backup.imported()).toBeNull();
    expect(toasts.fail).toHaveBeenCalledWith("Could not import the workspace", "locked");
  });

  it("imports nothing after cancel", async () => {
    const { registry, backup, ipc } = open();
    await choose(registry).run();

    backup.cancelImport();
    await backup.applyImport();

    expect(backup.pending()).toBeNull();
    expect(ipc.workspaceImport).not.toHaveBeenCalled();
  });
});
