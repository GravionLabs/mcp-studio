import type { TemplateRef } from "@angular/core";
import type { HxSettingsRegistry } from "@gravionlabs/helix-app";
import type { KeyValueStore } from "../../core/storage";

export const SETTINGS_GROUP_DATA = "data";
export const SETTINGS_GROUP_INTEGRATIONS = "integrations";
/** Holds the settings that have no page of their own yet (removed with #346). */
export const SETTINGS_PAGE_LEGACY = "legacy";

export const SETTINGS_PAGE_STORAGE_KEY = "mcp-studio.settings.page";
export const SETTINGS_COLLAPSED_STORAGE_KEY = "mcp-studio.settings.collapsed";

/** What the app's pages render that only a component can provide. */
export interface StudioSettingsDeps {
  /** The content of the `legacy` page. */
  legacy: TemplateRef<unknown>;
}

/**
 * Registers the app's groups, between the shared ones of Helix, and their pages. Returns one function that
 * removes all of them again.
 */
export function registerStudioSettings(
  registry: HxSettingsRegistry,
  deps: StudioSettingsDeps,
): () => void {
  const unregister = [
    registry.registerGroup({ id: SETTINGS_GROUP_DATA, title: "Data", order: 100 }),
    registry.registerGroup({ id: SETTINGS_GROUP_INTEGRATIONS, title: "Integrations", order: 200 }),
    registry.registerPage({
      id: SETTINGS_PAGE_LEGACY,
      group: SETTINGS_GROUP_DATA,
      title: "History & data",
      sections: () => [
        {
          id: "legacy",
          items: [
            {
              id: "legacy",
              kind: "custom",
              label: "History & data",
              keywords: [
                "history",
                "retention",
                "storage",
                "backup",
                "import",
                "export",
                "OpenTelemetry",
              ],
              template: deps.legacy,
            },
          ],
        },
      ],
    }),
  ];
  return () => {
    // Backwards: the page goes before its group.
    while (unregister.length > 0) unregister.pop()?.();
  };
}

/** The last shown page; empty without one, which the registry resolves to its first page, as an unknown id. */
export function loadSettingsPage(store: KeyValueStore): string {
  return store.get(SETTINGS_PAGE_STORAGE_KEY) ?? "";
}

export function saveSettingsPage(store: KeyValueStore, page: string): void {
  store.set(SETTINGS_PAGE_STORAGE_KEY, page);
}

/** The ids of the closed groups; none when nothing or something else than a list of ids is stored. */
export function loadCollapsedGroups(store: KeyValueStore): readonly string[] {
  try {
    const value: unknown = JSON.parse(store.get(SETTINGS_COLLAPSED_STORAGE_KEY) ?? "[]");
    return Array.isArray(value) && value.every((id) => typeof id === "string") ? value : [];
  } catch {
    return [];
  }
}

export function saveCollapsedGroups(store: KeyValueStore, ids: readonly string[]): void {
  store.set(SETTINGS_COLLAPSED_STORAGE_KEY, JSON.stringify(ids));
}
