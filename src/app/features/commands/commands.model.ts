// The commands of the palette and what was used last, without I/O beside the given store.

import type { HxCommand } from "@gravionlabs/helix-app";
import type { KeyValueStore } from "../../core/storage";
import { ACTIVITY_PAGES } from "../../ui/activity-bar/activity-bar.items";

const RECENT_KEY = "mcp-studio.palette.recent";

/** What the commands act on. */
export interface CommandDeps {
  navigate(url: string): unknown;
  toggleTheme(): void;
  toggleInspector(): void;
  readonly palette: { isOpen(): boolean; open(): void };
}

/** The pages that are not in the activity bar, as `[id, title, route]`. */
const OTHER_PAGES = [
  ["start", "Start page", "/"],
  ["servers-new", "New server", "/servers/new"],
  ["servers-import", "Import servers", "/servers/import"],
  ["servers-registry", "Browse registry", "/servers/registry"],
] as const;

/** Every command of the app. The ids are stable: the recent list keeps them across restarts. */
export function fixedCommands(deps: CommandDeps): readonly HxCommand[] {
  const page = (id: string, title: string, route: string): HxCommand => ({
    id: `page:${id}`,
    title,
    group: "Pages",
    run: () => deps.navigate(route),
  });
  return [
    ...OTHER_PAGES.map(([id, title, route]) => page(id, title, route)),
    ...ACTIVITY_PAGES.map(({ id, label }) => page(id, label, `/${id}`)),
    {
      id: "action:theme",
      title: "Toggle light and dark theme",
      group: "Actions",
      run: () => deps.toggleTheme(),
    },
    {
      id: "action:inspector",
      title: "Show or hide the inspector",
      group: "Actions",
      run: () => deps.toggleInspector(),
    },
    // Disabled while the palette is open, so it is not listed in its own list.
    {
      id: "palette:open",
      title: "Open the command palette",
      shortcut: "Mod+K",
      enabled: () => !deps.palette.isOpen(),
      run: () => deps.palette.open(),
    },
  ];
}

/** The ids of the commands used last, the newest first; empty unless a list of strings is stored. */
export function readRecent(store: KeyValueStore): readonly string[] {
  try {
    const value: unknown = JSON.parse(store.get(RECENT_KEY) ?? "[]");
    if (!Array.isArray(value) || !value.every((id) => typeof id === "string")) return [];
    // A repeated id would be listed twice.
    return [...new Set<string>(value)];
  } catch {
    return [];
  }
}

export function writeRecent(store: KeyValueStore, ids: readonly string[]): void {
  store.set(RECENT_KEY, JSON.stringify(ids));
}
