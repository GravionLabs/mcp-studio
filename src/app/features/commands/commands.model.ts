// The commands of the palette and what was used last, without I/O beside the given store.

import { hxSanitizeBindings } from "@gravionlabs/helix-app";
import type { HxCommand } from "@gravionlabs/helix-app";
import type {
  FlowRecord,
  SavedRequest,
  ServerDefinition,
  TestSuite,
  ToolInfo,
} from "../../core/bindings";
import type { ConnectionState } from "../../core/connection-status.service";
import type { KeyValueStore } from "../../core/storage";
import { ACTIVITY_PAGES } from "../../ui/activity-bar/activity-bar.items";
import type { FolderOption } from "../collections/collections.model";

const RECENT_KEY = "mcp-studio.palette.recent";
const SHORTCUTS_KEY = "mcp-studio.shortcuts";

/** What the commands act on. */
export interface CommandDeps {
  navigate(url: string): unknown;
  toggleTheme(): void;
  toggleInspector(): void;
  readonly palette: { isOpen(): boolean; open(): void };
  /** The tool playground on screen, or null. */
  playground(): { canRun(): boolean; run(): void } | null;
  readonly inspector: {
    /** Whether the inspector is shown and has messages. */
    canStep(): boolean;
    step(step: 1 | -1): void;
    /** Shows the inspector and puts the focus in its search field. */
    search(): void;
  };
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
    // `?` needs Shift on the common layouts, and Helix compares Shift exactly.
    {
      ...page("shortcuts", "Keyboard shortcuts", "/settings?page=shortcuts"),
      shortcut: "Shift+?",
    },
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
    {
      id: "playground:run",
      title: "Run the tool",
      group: "Actions",
      shortcut: "Mod+Enter",
      enabled: () => deps.playground()?.canRun() ?? false,
      run: () => deps.playground()?.run(),
    },
    {
      id: "inspector:search",
      title: "Search the payloads in the inspector",
      group: "Actions",
      shortcut: "Mod+Shift+F",
      run: () => deps.inspector.search(),
    },
    {
      id: "inspector:next",
      title: "Next message in the inspector",
      group: "Actions",
      shortcut: "J",
      enabled: () => deps.inspector.canStep(),
      run: () => deps.inspector.step(1),
    },
    {
      id: "inspector:previous",
      title: "Previous message in the inspector",
      group: "Actions",
      shortcut: "K",
      enabled: () => deps.inspector.canStep(),
      run: () => deps.inspector.step(-1),
    },
    // Disabled while the palette is open, so it is not listed in its own list.
    {
      id: "palette:open",
      title: "Open the command palette",
      group: "Actions",
      shortcut: "Mod+K",
      enabled: () => !deps.palette.isOpen(),
      run: () => deps.palette.open(),
    },
  ];
}

/** A command for something the user made, registered and removed as that changes. */
export interface StudioCommand extends HxCommand {
  readonly path?: readonly string[];
  readonly queryParams?: Record<string, string>;
}

/** One that opens a route. */
export interface EntryCommand extends StudioCommand {
  readonly path: readonly string[];
}

export type OpenRoute = (path: readonly string[], queryParams?: Record<string, string>) => unknown;

function entry(command: Omit<EntryCommand, "run">, open: OpenRoute): EntryCommand {
  return { ...command, run: () => open(command.path, command.queryParams) };
}

export function serverCommands(
  servers: readonly ServerDefinition[],
  open: OpenRoute,
): readonly EntryCommand[] {
  return servers.map(({ id, name }) =>
    entry({ id: `server:${id}`, title: name, group: "Servers", path: ["/servers", id] }, open),
  );
}

/** How a server is connected now, and what changes that. */
export interface ConnectionActions {
  stateOf(serverId: string): ConnectionState;
  /** Whether a call or a sign-in runs for the server. */
  busy(serverId: string): boolean;
  connect(serverId: string): Promise<void>;
  disconnect(serverId: string): Promise<void>;
}

/**
 * "Connect" and "Disconnect" for every server. `enabled` follows the state, so at most one of the two
 * is listed, and none while the server is connecting or busy.
 */
export function connectionCommands(
  servers: readonly ServerDefinition[],
  connection: ConnectionActions,
): readonly StudioCommand[] {
  return servers.flatMap(({ id, name }): StudioCommand[] => [
    {
      id: `connect:${id}`,
      title: `Connect ${name}`,
      group: "Servers",
      enabled: () => {
        const state = connection.stateOf(id);
        return (state === "disconnected" || state === "error") && !connection.busy(id);
      },
      run: () => connection.connect(id),
    },
    {
      id: `disconnect:${id}`,
      title: `Disconnect ${name}`,
      group: "Servers",
      enabled: () => connection.stateOf(id) === "connected" && !connection.busy(id),
      run: () => connection.disconnect(id),
    },
  ]);
}

/** The tools of the given servers; `toolsOf` answers with none for a server that offers none now. */
export function toolCommands(
  servers: readonly ServerDefinition[],
  toolsOf: (serverId: string) => readonly ToolInfo[],
  open: OpenRoute,
): readonly EntryCommand[] {
  return servers.flatMap((server) =>
    toolsOf(server.id).map((tool) =>
      entry(
        {
          id: `tool:${server.id}:${tool.name}`,
          title: tool.title || tool.name,
          keywords: [tool.name],
          detail: server.name,
          group: "Tools",
          path: ["/servers", server.id, "tools", tool.name],
        },
        open,
      ),
    ),
  );
}

/**
 * The saved requests that call a tool of one of the servers. The store of the collections keeps the
 * requests of a deleted server until its next load, so they are left out here.
 */
export function requestCommands(
  requests: readonly SavedRequest[],
  folders: readonly FolderOption[],
  servers: readonly ServerDefinition[],
  open: OpenRoute,
): readonly EntryCommand[] {
  const paths = new Map(folders.map(({ id, label }) => [id, label]));
  const known = new Set(servers.map((server) => server.id));
  return requests.flatMap(({ id, name, serverId, toolName, collectionId }) => {
    if (!toolName || !known.has(serverId)) return [];
    const folder = paths.get(collectionId);
    return entry(
      {
        id: `request:${id}`,
        title: name,
        detail: folder,
        // The palette does not search the detail.
        keywords: folder ? [folder] : [],
        group: "Saved requests",
        path: ["/servers", serverId, "tools", toolName],
        queryParams: { request: id },
      },
      open,
    );
  });
}

/** For every flow one command that opens it in the editor and one that opens its run panel. */
export function flowCommands(
  flows: readonly FlowRecord[],
  open: OpenRoute,
): readonly EntryCommand[] {
  return flows.flatMap(({ id, flow: { name } }) => [
    entry({ id: `flow:${id}`, title: name, group: "Flows", path: ["/flows", id, "edit"] }, open),
    entry(
      {
        id: `flow-run:${id}`,
        title: `Run ${name}`,
        group: "Flows",
        path: ["/flows"],
        queryParams: { run: id },
      },
      open,
    ),
  ]);
}

/** The test suites of the given servers; one of a deleted server is left out. */
export function suiteCommands(
  suites: readonly TestSuite[],
  servers: readonly ServerDefinition[],
  open: OpenRoute,
): readonly EntryCommand[] {
  const names = new Map(servers.map((server) => [server.id, server.name]));
  return suites.flatMap(({ id, name, serverId }) => {
    const server = names.get(serverId);
    if (server === undefined) return [];
    return entry(
      {
        id: `suite:${id}`,
        title: name,
        detail: server,
        // The palette does not search the detail.
        keywords: [server],
        group: "Test suites",
        path: ["/suites"],
        queryParams: { server: serverId, suite: id },
      },
      open,
    );
  });
}

export interface CommandDiff {
  readonly add: readonly StudioCommand[];
  readonly replace: readonly StudioCommand[];
  /** Ids. */
  readonly remove: readonly string[];
}

/** What a command shows and where it leads; `run` is a new function every time. */
const content = (command: StudioCommand) =>
  JSON.stringify([
    command.title,
    command.detail,
    command.group,
    command.keywords,
    command.path,
    command.queryParams,
  ]);

/** What turns the registered commands into the wanted ones. Of two with one id, the last counts. */
export function diffCommands(
  registered: ReadonlyMap<string, StudioCommand>,
  wanted: readonly StudioCommand[],
): CommandDiff {
  const next = new Map(wanted.map((command) => [command.id, command]));
  const add: StudioCommand[] = [];
  const replace: StudioCommand[] = [];
  for (const [id, command] of next) {
    const current = registered.get(id);
    if (!current) add.push(command);
    else if (content(current) !== content(command)) replace.push(command);
  }
  return { add, replace, remove: [...registered.keys()].filter((id) => !next.has(id)) };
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

/** The keys the user chose, by command id, `""` for a removed one; none when nothing can be read. */
export function readShortcuts(store: KeyValueStore): Readonly<Record<string, string>> {
  try {
    return hxSanitizeBindings(JSON.parse(store.get(SHORTCUTS_KEY) ?? "{}"));
  } catch {
    return {};
  }
}

export function writeShortcuts(
  store: KeyValueStore,
  shortcuts: Readonly<Record<string, string>>,
): void {
  store.set(SHORTCUTS_KEY, JSON.stringify(shortcuts));
}
