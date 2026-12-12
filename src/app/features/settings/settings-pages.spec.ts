import type { TemplateRef } from "@angular/core";
import { Injector } from "@angular/core";
import {
  HX_SETTINGS_GROUP_APPEARANCE,
  HX_SETTINGS_GROUP_GENERAL,
  HxSettingsRegistry,
} from "@gravionlabs/helix-app";
import { describe, expect, it } from "vitest";
import { memoryStore } from "../../core/storage";
import {
  SETTINGS_COLLAPSED_STORAGE_KEY,
  SETTINGS_GROUP_DATA,
  SETTINGS_GROUP_INTEGRATIONS,
  SETTINGS_PAGE_LEGACY,
  SETTINGS_PAGE_STORAGE_KEY,
  loadCollapsedGroups,
  loadSettingsPage,
  registerStudioSettings,
  saveCollapsedGroups,
  saveSettingsPage,
} from "./settings-pages";

const legacy = {} as TemplateRef<unknown>;

function newRegistry(): HxSettingsRegistry {
  return Injector.create({ providers: [{ provide: HxSettingsRegistry }] }).get(HxSettingsRegistry);
}

const groupIds = (registry: HxSettingsRegistry): string[] => registry.groups().map((g) => g.id);

describe("registerStudioSettings", () => {
  it("registers the app's groups between the shared ones", () => {
    const registry = newRegistry();

    registerStudioSettings(registry, { legacy });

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

    registerStudioSettings(registry, { legacy });

    const page = registry.resolve(SETTINGS_PAGE_LEGACY);
    expect(page).toMatchObject({ id: SETTINGS_PAGE_LEGACY, group: SETTINGS_GROUP_DATA });
    const items = page?.sections().flatMap((section) => section.items);
    expect(items).toHaveLength(1);
    expect(items?.[0]).toMatchObject({ kind: "custom", template: legacy });
    expect(items?.[0]?.keywords).toEqual([
      "history",
      "retention",
      "storage",
      "backup",
      "import",
      "export",
      "OpenTelemetry",
    ]);
  });

  it("removes its groups and pages again, and can register them a second time", () => {
    const registry = newRegistry();

    registerStudioSettings(registry, { legacy })();

    expect(groupIds(registry)).toEqual([HX_SETTINGS_GROUP_APPEARANCE, HX_SETTINGS_GROUP_GENERAL]);
    expect(registry.resolve(SETTINGS_PAGE_LEGACY)).toBeUndefined();

    registerStudioSettings(registry, { legacy });
    expect(registry.resolve(SETTINGS_PAGE_LEGACY)?.id).toBe(SETTINGS_PAGE_LEGACY);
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
    registerStudioSettings(registry, { legacy });
    const store = memoryStore({ [SETTINGS_PAGE_STORAGE_KEY]: "gone" });

    expect(registry.resolve(loadSettingsPage(store))?.id).toBe(SETTINGS_PAGE_LEGACY);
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
