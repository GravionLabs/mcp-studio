import type { HxSettingItem, HxSettingsSection } from "@gravionlabs/helix-app";
import type { TemplateRef } from "@angular/core";
import { Injector } from "@angular/core";
import {
  HX_SETTINGS_GROUP_APPEARANCE,
  HX_SETTINGS_GROUP_GENERAL,
  HxSettingsRegistry,
  hxFilterSettings,
} from "@gravionlabs/helix-app";
import { describe, expect, it, vi } from "vitest";
import type { RetentionPolicy } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { memoryStore } from "../../core/storage";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import type { BackupSettings } from "./backup-settings";
import { RetentionSettings } from "./retention-settings";
import {
  SETTINGS_COLLAPSED_STORAGE_KEY,
  SETTINGS_GROUP_DATA,
  SETTINGS_GROUP_INTEGRATIONS,
  SETTINGS_PAGE_HISTORY,
  SETTINGS_PAGE_LEGACY,
  SETTINGS_PAGE_STORAGE,
  SETTINGS_PAGE_STORAGE_KEY,
  loadCollapsedGroups,
  loadSettingsPage,
  registerStudioSettings,
  saveCollapsedGroups,
  saveSettingsPage,
} from "./settings-pages";

const legacy = {} as TemplateRef<unknown>;
const hasEmptyNumberField = () => false;
const backupPreview = {} as TemplateRef<unknown>;
const backup = { busy: () => false } as unknown as BackupSettings;
const deps = {
  legacy,
  retention: newRetention().retention,
  backup,
  backupPreview,
  hasEmptyNumberField,
};

function newRetention(confirmed = true) {
  const ipc = {
    retentionGet: vi.fn(() => Promise.resolve({ maxAgeDays: 30, maxMessages: 5000 })),
    retentionSet: vi.fn((policy: RetentionPolicy) => Promise.resolve(policy)),
    storageInfo: vi.fn(() =>
      Promise.resolve({ databaseBytes: 2048, messages: 1, historyEntries: 2 }),
    ),
    historyDeleteAll: vi.fn(() => Promise.resolve(3)),
  };
  const dialogs = { confirm: vi.fn(() => Promise.resolve(confirmed)) };
  const toasts = { info: vi.fn(), fail: vi.fn() };
  const retention = Injector.create({
    providers: [
      { provide: RetentionSettings },
      { provide: TauriIpcService, useValue: ipc },
      { provide: DialogService, useValue: dialogs },
      { provide: ToastService, useValue: toasts },
    ],
  }).get(RetentionSettings);
  return { retention, ipc, dialogs, toasts };
}

function newRegistry(): HxSettingsRegistry {
  return Injector.create({ providers: [{ provide: HxSettingsRegistry }] }).get(HxSettingsRegistry);
}

const groupIds = (registry: HxSettingsRegistry): string[] => registry.groups().map((g) => g.id);

describe("registerStudioSettings", () => {
  it("registers the app's groups between the shared ones", () => {
    const registry = newRegistry();

    registerStudioSettings(registry, deps);

    expect(groupIds(registry)).toEqual([
      HX_SETTINGS_GROUP_APPEARANCE,
      SETTINGS_GROUP_DATA,
      SETTINGS_GROUP_INTEGRATIONS,
      HX_SETTINGS_GROUP_GENERAL,
    ]);
    expect(registry.groups().map((g) => g.title)).toEqual([
      "Appearance & Behavior",
      "Data",
      "Integrations",
      "General",
    ]);
  });

  it("puts the legacy page with its custom item into the data group", () => {
    const registry = newRegistry();

    registerStudioSettings(registry, deps);

    const page = registry.resolve(SETTINGS_PAGE_LEGACY);
    expect(page).toMatchObject({ id: SETTINGS_PAGE_LEGACY, group: SETTINGS_GROUP_DATA });
    const items = page?.sections().flatMap((section) => section.items);
    expect(items).toHaveLength(1);
    expect(items?.[0]).toMatchObject({ kind: "custom", template: legacy });
    expect(items?.[0]?.keywords).toEqual(["export", "OpenTelemetry"]);
  });

  it("removes its groups and pages again, and can register them a second time", () => {
    const registry = newRegistry();

    registerStudioSettings(registry, deps)();

    expect(groupIds(registry)).toEqual([HX_SETTINGS_GROUP_APPEARANCE, HX_SETTINGS_GROUP_GENERAL]);
    expect(registry.resolve(SETTINGS_PAGE_LEGACY)).toBeUndefined();

    registerStudioSettings(registry, deps);
    expect(registry.resolve(SETTINGS_PAGE_LEGACY)?.id).toBe(SETTINGS_PAGE_LEGACY);
  });
});

/** Registers the pages over fresh fakes and loads them, as opening the settings tab does. */
async function openSettings(options: { confirmed?: boolean } = {}) {
  const fakes = { ...newRetention(options.confirmed), emptyField: false };
  const registry = newRegistry();
  registerStudioSettings(registry, {
    ...deps,
    retention: fakes.retention,
    hasEmptyNumberField: () => fakes.emptyField,
  });
  fakes.retention.load();
  await vi.waitFor(() => expect(fakes.retention.storageText()).not.toBe("Loading…"));
  return Object.assign(fakes, { registry });
}

function section(registry: HxSettingsRegistry, page: string): HxSettingsSection {
  const [first] = registry.resolve(page)?.sections() ?? [];
  if (!first) throw new Error(`no section on ${page}`);
  return first;
}

function item<K extends HxSettingItem["kind"]>(
  registry: HxSettingsRegistry,
  page: string,
  id: string,
  kind: K,
): Extract<HxSettingItem, { kind: K }> {
  const found = section(registry, page).items.find((i) => i.id === id);
  if (found?.kind !== kind) throw new Error(`no ${kind} item ${id}`);
  return found as Extract<HxSettingItem, { kind: K }>;
}

const days = (registry: HxSettingsRegistry) =>
  item(registry, SETTINGS_PAGE_HISTORY, "max-age-days", "number");
const messages = (registry: HxSettingsRegistry) =>
  item(registry, SETTINGS_PAGE_HISTORY, "max-messages", "number");
const form = (registry: HxSettingsRegistry) => {
  const found = section(registry, SETTINGS_PAGE_HISTORY).form;
  if (!found) throw new Error("no form");
  return found;
};

describe("History page", () => {
  it("is the first page of the data group, before Storage", () => {
    const registry = newRegistry();
    registerStudioSettings(registry, deps);

    const data = registry.groups().find((g) => g.id === SETTINGS_GROUP_DATA);

    expect(data?.pages.map((p) => p.title)).toEqual(["History", "Storage", "Backup", "Export"]);
  });

  it("shows the stored limits and has nothing to save", async () => {
    const { registry } = await openSettings();

    expect(days(registry).get()).toBe(30);
    expect(messages(registry).get()).toBe(5000);
    expect(form(registry).dirty()).toBe(false);
  });

  it("only stages a changed value until it is saved", async () => {
    const { registry, ipc } = await openSettings();

    await days(registry).set(7);

    expect(days(registry).get()).toBe(7);
    expect(form(registry).dirty()).toBe(true);
    expect(ipc.retentionSet).not.toHaveBeenCalled();

    await days(registry).set(30);
    expect(form(registry).dirty()).toBe(false);
  });

  it("saves both limits, then refreshes the storage figures", async () => {
    const { registry, ipc, toasts } = await openSettings();
    ipc.storageInfo.mockResolvedValue({ databaseBytes: 1024, messages: 0, historyEntries: 0 });

    await days(registry).set(7);
    await form(registry).save();

    expect(ipc.retentionSet).toHaveBeenCalledExactlyOnceWith({ maxAgeDays: 7, maxMessages: 5000 });
    expect(toasts.info).toHaveBeenCalledWith("Retention saved; older history was deleted.");
    expect(form(registry).dirty()).toBe(false);
    expect(item(registry, SETTINGS_PAGE_STORAGE, "size", "readonly").value()).toContain("1.0 KB");
  });

  it.each([0, -3, 1.5, 4000])("does not save %s days and says why", async (value) => {
    const { registry, ipc } = await openSettings();

    await days(registry).set(value);

    await expect(async () => form(registry).save()).rejects.toThrow(
      "Keep history for 1 to 3650 days.",
    );
    expect(ipc.retentionSet).not.toHaveBeenCalled();
  });

  it.each([0, 2.5, 10_000_001])("does not save %s messages and says why", async (value) => {
    const { registry, ipc } = await openSettings();

    await messages(registry).set(value);

    await expect(async () => form(registry).save()).rejects.toThrow(
      "Keep 1 to 10,000,000 messages.",
    );
    expect(ipc.retentionSet).not.toHaveBeenCalled();
  });

  it("does not save while a field is empty", async () => {
    const opened = await openSettings();

    // Deleting "30" key by key stages 3; the empty field itself is never reported.
    await days(opened.registry).set(3);
    opened.emptyField = true;

    await expect(async () => form(opened.registry).save()).rejects.toThrow(
      "Keep history for 1 to 3650 days.",
    );
    expect(opened.ipc.retentionSet).not.toHaveBeenCalled();
  });

  it("keeps the staged value when saving fails", async () => {
    const { registry, ipc, toasts } = await openSettings();
    ipc.retentionSet.mockRejectedValue("locked");

    await days(registry).set(7);
    await form(registry).save();

    expect(toasts.fail).toHaveBeenCalledWith("Could not save the retention settings", "locked");
    expect(days(registry).get()).toBe(7);
    expect(form(registry).dirty()).toBe(true);
  });

  it("cannot be changed or saved when the policy did not load", async () => {
    const { retention, ipc, toasts } = newRetention();
    ipc.retentionGet.mockRejectedValue("broken");
    const registry = newRegistry();
    registerStudioSettings(registry, { ...deps, retention });

    retention.load();
    await vi.waitFor(() =>
      expect(toasts.fail).toHaveBeenCalledWith("Could not load the retention settings", "broken"),
    );
    await days(registry).set(7);
    await form(registry).save();

    expect(days(registry).disabled?.()).toBe(true);
    expect(form(registry).dirty()).toBe(false);
    expect(ipc.retentionSet).not.toHaveBeenCalled();
  });
});

describe("Storage page", () => {
  const remove = (registry: HxSettingsRegistry) =>
    item(registry, SETTINGS_PAGE_STORAGE, "delete-history", "action");

  it("shows the size, or that it is loading", async () => {
    const registry = newRegistry();
    registerStudioSettings(registry, { ...deps, retention: newRetention().retention });
    expect(item(registry, SETTINGS_PAGE_STORAGE, "size", "readonly").value()).toBe("Loading…");

    const opened = await openSettings();
    expect(item(opened.registry, SETTINGS_PAGE_STORAGE, "size", "readonly").value()).toBe(
      "2.0 KB on disk · 1 message · 2 tool calls in the history",
    );
  });

  it("asks before deleting, then deletes and refreshes", async () => {
    const { registry, ipc, dialogs, toasts } = await openSettings();

    await remove(registry).run();

    expect(dialogs.confirm).toHaveBeenCalledWith(expect.stringContaining("Delete all recorded"), {
      confirmLabel: "Delete history",
      danger: true,
    });
    expect(ipc.historyDeleteAll).toHaveBeenCalledOnce();
    expect(ipc.storageInfo).toHaveBeenCalledTimes(2);
    expect(toasts.info).toHaveBeenCalledWith("Deleted 3 messages.");
  });

  it("deletes nothing when cancelled", async () => {
    const { registry, ipc } = await openSettings({ confirmed: false });

    await remove(registry).run();

    expect(ipc.historyDeleteAll).not.toHaveBeenCalled();
  });
});

describe("settings search", () => {
  it.each([
    ["retention", SETTINGS_PAGE_HISTORY],
    ["days", SETTINGS_PAGE_HISTORY],
    ["delete", SETTINGS_PAGE_STORAGE],
  ])("finds %j", (query, page) => {
    const registry = newRegistry();
    registerStudioSettings(registry, deps);

    const found = hxFilterSettings(registry.groups(), query).flatMap((g) => g.pages);

    expect(found.map((p) => p.id)).toContain(page);
  });
});

describe("settings page persistence", () => {
  it("reads and writes the page", () => {
    const store = memoryStore();
    expect(loadSettingsPage(store)).toBe("");

    saveSettingsPage(store, SETTINGS_PAGE_LEGACY);

    expect(store.get(SETTINGS_PAGE_STORAGE_KEY)).toBe(SETTINGS_PAGE_LEGACY);
    expect(loadSettingsPage(store)).toBe(SETTINGS_PAGE_LEGACY);
  });

  it("leaves an unknown stored page to the registry, which shows its first page", () => {
    const registry = newRegistry();
    registerStudioSettings(registry, deps);
    const store = memoryStore({ [SETTINGS_PAGE_STORAGE_KEY]: "gone" });

    expect(registry.resolve(loadSettingsPage(store))?.id).toBe(SETTINGS_PAGE_HISTORY);
  });
});

describe("collapsed groups persistence", () => {
  it("reads and writes the closed groups", () => {
    const store = memoryStore();
    expect(loadCollapsedGroups(store)).toEqual([]);

    saveCollapsedGroups(store, [SETTINGS_GROUP_DATA]);

    expect(store.get(SETTINGS_COLLAPSED_STORAGE_KEY)).toBe('["data"]');
    expect(loadCollapsedGroups(store)).toEqual([SETTINGS_GROUP_DATA]);
  });

  it.each(["", "not json", "null", "42", '"data"', '{"data":true}', '["data",1]'])(
    "ignores the stored value %j",
    (stored) => {
      const store = memoryStore({ [SETTINGS_COLLAPSED_STORAGE_KEY]: stored });

      expect(loadCollapsedGroups(store)).toEqual([]);
    },
  );
});
