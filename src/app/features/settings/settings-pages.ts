import type { TemplateRef } from "@angular/core";
import type { HxSettingsRegistry } from "@gravionlabs/helix-app";
import type { KeyValueStore } from "../../core/storage";
import type { BackupSettings } from "./backup-settings";
import type { RetentionSettings } from "./retention-settings";

export const SETTINGS_GROUP_DATA = "data";
export const SETTINGS_GROUP_INTEGRATIONS = "integrations";
export const SETTINGS_PAGE_HISTORY = "history";
export const SETTINGS_PAGE_STORAGE = "storage";
export const SETTINGS_PAGE_BACKUP = "backup";
/** Holds the settings that have no page of their own yet (removed with #346). */
export const SETTINGS_PAGE_LEGACY = "legacy";

export const SETTINGS_PAGE_STORAGE_KEY = "mcp-studio.settings.page";
export const SETTINGS_COLLAPSED_STORAGE_KEY = "mcp-studio.settings.collapsed";

/** What the app's pages need that only a component can provide. */
export interface StudioSettingsDeps {
  /** The content of the `legacy` page. */
  legacy: TemplateRef<unknown>;
  /** The state of the History and Storage pages. */
  retention: RetentionSettings;
  /** The state of the Backup page. */
  backup: BackupSettings;
  /** The import preview on the Backup page. */
  backupPreview: TemplateRef<unknown>;
  /** Whether a number field on the shown page is empty, which the items are not told. */
  hasEmptyNumberField: () => boolean;
}

/**
 * Registers the app's groups, between the shared ones of Helix, and their pages. Returns one function that
 * removes all of them again.
 */
export function registerStudioSettings(
  registry: HxSettingsRegistry,
  deps: StudioSettingsDeps,
): () => void {
  const { retention, backup } = deps;
  const unregister = [
    registry.registerGroup({ id: SETTINGS_GROUP_DATA, title: "Data", order: 100 }),
    registry.registerGroup({ id: SETTINGS_GROUP_INTEGRATIONS, title: "Integrations", order: 200 }),
    registry.registerPage({
      id: SETTINGS_PAGE_HISTORY,
      group: SETTINGS_GROUP_DATA,
      title: "History",
      order: 10,
      sections: () => [
        {
          id: "retention",
          title: "Retention",
          description:
            "Recorded messages and the tool call history are deleted when they are older than the age " +
            "limit or beyond the message limit. The limits are applied when the app starts and when " +
            "you save them.",
          // No `min` or `max` on the items: the number field would move a typed 0 to 1, and Save would
          // then delete nearly all history. `save` rejects out-of-range values instead.
          form: { dirty: retention.dirty, save: () => retention.save(deps.hasEmptyNumberField()) },
          items: [
            {
              id: "max-age-days",
              kind: "number",
              label: "Keep history for (days)",
              get: () => retention.value("maxAgeDays"),
              set: (value) => retention.stage("maxAgeDays", value),
              disabled: () => !retention.loaded() || retention.busy(),
            },
            {
              id: "max-messages",
              kind: "number",
              label: "Keep at most (messages)",
              get: () => retention.value("maxMessages"),
              set: (value) => retention.stage("maxMessages", value),
              disabled: () => !retention.loaded() || retention.busy(),
            },
          ],
        },
      ],
    }),
    registry.registerPage({
      id: SETTINGS_PAGE_STORAGE,
      group: SETTINGS_GROUP_DATA,
      title: "Storage",
      order: 20,
      sections: () => [
        {
          id: "storage",
          items: [
            {
              id: "size",
              kind: "readonly",
              label: "Database",
              value: retention.storageText,
            },
            {
              id: "delete-history",
              kind: "action",
              label: "Delete history now",
              buttonLabel: "Delete history",
              severity: "danger",
              run: () => retention.deleteHistory(),
              disabled: retention.busy,
            },
          ],
        },
      ],
    }),
    registry.registerPage({
      id: SETTINGS_PAGE_BACKUP,
      group: SETTINGS_GROUP_DATA,
      title: "Backup",
      order: 30,
      sections: () => [
        {
          id: "workspace",
          title: "Workspace",
          description:
            "Saves servers, environments, collections, flows, test suites and prices to one file, for " +
            "example to move to another computer. The file names the secrets they use but holds none " +
            "of their values. History is not included.",
          items: [
            {
              id: "save-workspace",
              kind: "action",
              label: "Save workspace",
              buttonLabel: "Save workspace…",
              run: () => backup.exportWorkspace(),
              disabled: backup.busy,
            },
            {
              id: "import-workspace",
              kind: "action",
              label: "Import workspace",
              buttonLabel: "Import workspace…",
              run: () => backup.chooseImport(),
              disabled: backup.busy,
            },
            {
              id: "import-preview",
              kind: "custom",
              // No label: the item shows nothing while no import is pending.
              label: "",
              keywords: ["import", "preview", "secrets"],
              template: deps.backupPreview,
            },
          ],
        },
      ],
    }),
    registry.registerPage({
      id: SETTINGS_PAGE_LEGACY,
      group: SETTINGS_GROUP_DATA,
      title: "Export",
      sections: () => [
        {
          id: "legacy",
          items: [
            {
              id: "legacy",
              kind: "custom",
              label: "Export",
              keywords: ["export", "OpenTelemetry"],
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
