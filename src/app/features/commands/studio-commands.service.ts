import { Service, computed, effect, inject, untracked } from "@angular/core";
import { Router } from "@angular/router";
import { HxCommandRegistry, HxPaletteRegistry, HxShortcutRegistry } from "@gravionlabs/helix-app";
import { ConnectionStatusService } from "../../core/connection-status.service";
import { KEY_VALUE_STORE } from "../../core/storage";
import { ThemeService } from "../../core/theme.service";
import { ToastService } from "../../core/toast.service";
import { PaneLayoutService } from "../../ui/pane-layout.service";
import { CollectionsStore } from "../collections/collections.store";
import { ExplorerStore } from "../explorer/explorer.store";
import { InspectorStore } from "../inspector/inspector.store";
import { PlaygroundRunner } from "../playground/playground-runner";
import { ServerConnection } from "../servers/server-connection.service";
import { ServersStore } from "../servers/servers.store";
import type { ConnectionActions, OpenRoute, StudioCommand } from "./commands.model";
import {
  connectionCommands,
  diffCommands,
  fixedCommands,
  readRecent,
  readShortcuts,
  requestCommands,
  serverCommands,
  toolCommands,
  writeRecent,
  writeShortcuts,
} from "./commands.model";

/**
 * Registers the commands of the app with Helix, those that open, connect and disconnect every server,
 * one for every tool of a connected server and saved request too, and keeps what the palette ran
 * last and the chosen keys.
 */
@Service()
export class StudioCommands {
  private readonly router = inject(Router);
  private readonly theme = inject(ThemeService);
  private readonly layout = inject(PaneLayoutService);
  private readonly palette = inject(HxPaletteRegistry);
  private readonly registry = inject(HxCommandRegistry);
  private readonly shortcuts = inject(HxShortcutRegistry);
  private readonly store = inject(KEY_VALUE_STORE);
  private readonly playground = inject(PlaygroundRunner);
  private readonly inspector = inject(InspectorStore);
  private readonly servers = inject(ServersStore);
  private readonly collections = inject(CollectionsStore);
  private readonly explorer = inject(ExplorerStore);
  private readonly status = inject(ConnectionStatusService);
  private readonly toasts = inject(ToastService);
  private readonly connection = inject(ServerConnection);
  private readonly registered = new Map<string, { command: StudioCommand; remove: () => void }>();

  private readonly entries = computed(() => {
    const servers = this.servers.servers();
    const open: OpenRoute = (path, queryParams) => this.router.navigate([...path], { queryParams });
    const connection: ConnectionActions = {
      stateOf: (id) => this.status.stateOf(id),
      busy: (id) => this.connection.busy(id)() || this.connection.signingIn(id)(),
      connect: (id) => this.connection.connect(id),
      disconnect: (id) => this.connection.disconnect(id),
    };
    return [
      ...serverCommands(servers, open),
      ...connectionCommands(servers, connection),
      ...toolCommands(
        servers,
        (id) => (this.isConnected(id) ? this.explorer.currentTools(id) : []),
        open,
      ),
      ...requestCommands(this.collections.requests(), this.collections.options(), servers, open),
    ];
  });

  readonly fixed = fixedCommands({
    navigate: (url) => this.router.navigateByUrl(url),
    toggleTheme: () => this.theme.toggle(),
    toggleInspector: () => this.layout.toggleInspector(),
    palette: this.palette,
    playground: () => this.playground.current(),
    inspector: {
      canStep: () => this.layout.inspectorOpen() && this.inspector.messages().length > 0,
      step: (step) => this.inspector.step(step),
      search: () => {
        if (!this.layout.inspectorOpen()) this.layout.toggleInspector();
        this.inspector.wantSearchFocus();
      },
    },
  });

  constructor() {
    for (const command of this.fixed) this.registry.register(command);
    this.palette.recent.set(readRecent(this.store));
    effect(() => writeRecent(this.store, this.palette.recent()));
    this.shortcuts.overrides.set(readShortcuts(this.store));
    effect(() => writeShortcuts(this.store, this.shortcuts.overrides()));
    effect(() => {
      const wanted = this.entries();
      // The registry calls read the signal they write, so they must not be dependencies.
      untracked(() => this.apply(wanted));
    });
    effect(() => {
      if (this.palette.opened() > 0) untracked(() => this.loadTools());
    });
    this.explorer
      .listen()
      .catch((error: unknown) => this.toasts.fail("Could not listen for list changes", error));
  }

  private isConnected(serverId: string): boolean {
    return this.status.stateOf(serverId) === "connected";
  }

  private loadTools(): void {
    for (const { id } of this.servers.servers()) {
      // A failure stays in the snapshot of that server.
      if (this.isConnected(id)) void this.explorer.ensureLoaded(id);
    }
  }

  private apply(wanted: readonly StudioCommand[]): void {
    const current = new Map([...this.registered].map(([id, entry]) => [id, entry.command]));
    const { add, replace, remove } = diffCommands(current, wanted);
    for (const id of remove) {
      this.registered.get(id)?.remove();
      this.registered.delete(id);
    }
    for (const command of [...add, ...replace]) {
      this.registered.set(command.id, { command, remove: this.registry.register(command) });
    }
  }
}
