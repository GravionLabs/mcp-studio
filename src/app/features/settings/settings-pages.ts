import type { TemplateRef } from "@angular/core";
import { HX_SETTINGS_GROUP_GENERAL, hxShortcutSettingsSections } from "@gravionlabs/helix-app";
import type { HxCommand, HxSettingsRegistry } from "@gravionlabs/helix-app";
import type { KeyValueStore } from "../../core/storage";
import type { TraceExportSettings } from "../traces/trace-export-settings";
import type { BackupSettings } from "./backup-settings";
import type { McpRegistrySettings } from "./mcp-registry-settings";
import type { RetentionSettings } from "./retention-settings";

export const SETTINGS_GROUP_DATA = "data";
export const SETTINGS_GROUP_INTEGRATIONS = "integrations";
export const SETTINGS_PAGE_HISTORY = "history";
export const SETTINGS_PAGE_STORAGE = "storage";
export const SETTINGS_PAGE_BACKUP = "backup";
export const SETTINGS_PAGE_OPENTELEMETRY = "opentelemetry";
export const SETTINGS_PAGE_MCP_REGISTRY = "mcp-registry";
export const SETTINGS_PAGE_SHORTCUTS = "shortcuts";
/** The page that the removed `legacy` page of the first settings tab opened as, kept for stored page ids. */
const SETTINGS_PAGE_LEGACY = "legacy";

export const SETTINGS_PAGE_STORAGE_KEY = "mcp-studio.settings.page";
export const SETTINGS_COLLAPSED_STORAGE_KEY = "mcp-studio.settings.collapsed";

/** What the app's pages need that only a component can provide. */
export interface StudioSettingsDeps {
  /** The commands the Keyboard shortcuts page lists. */
  commands: readonly HxCommand[];
  /** The state of the History and Storage pages. */
  retention: RetentionSettings;
  /** The state of the Backup page. */
  backup: BackupSettings;
  /** The import preview on the Backup page. */
  backupPreview: TemplateRef<unknown>;
  /** The state of the OpenTelemetry page. */
  traceExport: TraceExportSettings;
  /** The header editor on the OpenTelemetry page; gets the item as `$implicit`. */
  traceExportHeaders: TemplateRef<unknown>;
  /** The state of the MCP Registry page. */
  mcpRegistry: McpRegistrySettings;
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
  const { retention, backup, traceExport, mcpRegistry } = deps;
  registry.retire(SETTINGS_PAGE_LEGACY, SETTINGS_PAGE_HISTORY);
  const exportLocked = () => !traceExport.loaded() || traceExport.busy();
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
      id: SETTINGS_PAGE_OPENTELEMETRY,
      group: SETTINGS_GROUP_INTEGRATIONS,
      title: "OpenTelemetry",
      order: 10,
      sections: () => [
        {
          id: "export",
          title: "Export",
          description:
            "Send spans to an OpenTelemetry collector or backend such as Jaeger, Tempo, or Langfuse (OTLP " +
            "over HTTP, JSON). Only names, timing, status, and estimated token counts are sent, never " +
            "arguments or results. Off by default; turning it on sends only spans recorded afterwards.",
          form: { dirty: traceExport.dirty, save: () => traceExport.save() },
          items: [
            {
              id: "enabled",
              kind: "toggle",
              label: "Export spans",
              get: traceExport.enabled,
              set: (value) => traceExport.setEnabled(value),
              disabled: exportLocked,
            },
            {
              id: "endpoint",
              kind: "text",
              label: "Endpoint",
              placeholder: "http://localhost:4318",
              get: traceExport.endpoint,
              set: (value) => traceExport.setEndpoint(value),
              disabled: exportLocked,
            },
            {
              id: "headers",
              kind: "custom",
              label: "Headers",
              description:
                "For example an API key. Secret values are kept in the OS keyring, never in the database.",
              keywords: ["header", "API key", "secret"],
              template: deps.traceExportHeaders,
              disabled: exportLocked,
            },
          ],
        },
        {
          id: "status",
          title: "Status",
          items: [
            {
              id: "status",
              kind: "readonly",
              label: "Last export",
              value: traceExport.summary,
            },
            {
              id: "export-now",
              kind: "action",
              label: "Send the recorded spans now",
              buttonLabel: "Export now",
              run: () => traceExport.exportNow(),
              disabled: () => traceExport.busy() || !traceExport.exporting(),
            },
          ],
        },
      ],
    }),
    registry.registerPage({
      id: SETTINGS_PAGE_MCP_REGISTRY,
      group: SETTINGS_GROUP_INTEGRATIONS,
      title: "MCP Registry",
      order: 20,
      sections: () => [
        {
          id: "registry",
          title: "Registry",
          description:
            "The registry that Browse registry asks, for example the one of your company. It is only " +
            "contacted when you open that page. Reset brings the official one back.",
          form: { dirty: mcpRegistry.dirty, save: () => mcpRegistry.save() },
          items: [
            {
              id: "address",
              kind: "text",
              label: "Address",
              placeholder: "https://registry.modelcontextprotocol.io",
              get: mcpRegistry.value,
              set: (value) => mcpRegistry.stage(value),
              disabled: () => mcpRegistry.address() === null || mcpRegistry.busy(),
            },
            {
              id: "reset",
              kind: "action",
              label: "Official registry",
              buttonLabel: "Reset",
              run: () => mcpRegistry.reset(),
              disabled: mcpRegistry.busy,
            },
          ],
        },
      ],
    }),
    registry.registerPage({
      id: SETTINGS_PAGE_SHORTCUTS,
      group: HX_SETTINGS_GROUP_GENERAL,
      title: "Keyboard shortcuts",
      order: 10,
      sections: () => hxShortcutSettingsSections(deps.commands),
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
