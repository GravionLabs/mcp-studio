import {
  ChangeDetectionStrategy,
  Component,
  DestroyRef,
  computed,
  effect,
  inject,
  input,
  signal,
} from "@angular/core";
import { Router, RouterLink } from "@angular/router";
import {
  HxBadge,
  HxButton,
  HxTab,
  HxTabContent,
  HxTabList,
  HxTabPanel,
  HxTabPanels,
  HxTabs,
  HxTag,
} from "@gravionlabs/helix-ui";
import { ConnectionStatusService } from "../../core/connection-status.service";
import type { DefinitionChanges, LogEvent } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { DialogService } from "../../core/dialog.service";
import { ToastService } from "../../core/toast.service";
import { Explorer } from "../explorer/explorer";
import { ToolDocs } from "../docs/tool-docs";
import { ToolLint } from "../lint/tool-lint";
import { ContextCostPanel } from "../prices/context-cost-panel";
import { ProxyPanel } from "../proxy/proxy-panel";
import { LogLevel } from "./log-level";
import { BaselinePanel } from "./baseline-panel";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import {
  SERVER_TABS,
  type ServerTab,
  activeTab,
  definitionRows,
  needsAzureLogin,
  needsTenant,
  stateSeverity,
  visibleTabs,
} from "./server-detail.model";
import { DefinitionChangesStore } from "./definition-changes.store";
import { ServerConnection } from "./server-connection.service";
import { ServersStore } from "./servers.store";

/** The page of one server: connect, sign in, edit and delete it; the explorer and the rest are tabs. */
@Component({
  selector: "app-server-detail",
  imports: [
    RouterLink,
    Explorer,
    LogLevel,
    ProxyPanel,
    ContextCostPanel,
    ToolLint,
    ToolDocs,
    BaselinePanel,
    HxBadge,
    HxButton,
    HxTab,
    HxTabContent,
    HxTabList,
    HxTabPanel,
    HxTabPanels,
    HxTabs,
    HxTag,
  ],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./server-detail.html",
  styleUrl: "./server-detail.css",
})
export class ServerDetail {
  readonly id = input.required<string>();
  /** `?tab=client` opens that section; unknown or hidden sections are ignored. */
  readonly tab = input<string>();

  private readonly store = inject(ServersStore);
  private readonly definitions = inject(DefinitionChangesStore);
  private readonly router = inject(Router);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  private readonly tabs = inject(WorkspaceTabsService);
  private readonly ipc = inject(TauriIpcService);
  private readonly connection = inject(ServerConnection);
  private readonly destroyRef = inject(DestroyRef);
  protected readonly status = inject(ConnectionStatusService);
  protected readonly logs = signal<LogEvent[]>([]);
  protected readonly busy = computed(() => this.connection.busy(this.id())());
  protected readonly signedIn = computed(() => this.connection.signedIn(this.id())());
  protected readonly signingIn = computed(() => this.connection.signingIn(this.id())());
  protected readonly azureSigningIn = signal(false);
  protected readonly state = computed(() => this.status.stateOf(this.id()));
  protected readonly lastError = computed(
    () =>
      this.status.statuses().find((s) => s.serverId === this.id() && s.state === "error")?.message,
  );

  /** The tab the user picked; `null` until they pick one. */
  protected readonly selectedTab = signal<ServerTab | null>(null);
  private readonly connected = computed(() => this.state() === "connected");
  protected readonly visibleTabs = computed(() => visibleTabs(this.connected()));
  protected readonly activeTab = computed(() => activeTab(this.selectedTab(), this.connected()));

  protected readonly server = computed(() => this.store.byId().get(this.id()));
  protected readonly changes = computed(() => this.definitions.byServer().get(this.id()));
  protected readonly changedTools = computed(
    () => this.changes()?.tools.map((tool) => ({ ...tool, rows: definitionRows(tool) })) ?? [],
  );
  protected readonly markingSeen = signal(false);
  protected readonly loaded = this.store.loaded;

  constructor() {
    effect(() => {
      const wanted = SERVER_TABS.find((t) => t.id === this.tab());
      if (wanted) this.selectedTab.set(wanted.id);
    });
    effect(() => {
      const server = this.server();
      if (server) void this.connection.checkSignIn(server.id);
    });
    effect(() => {
      const id = this.id();
      this.logs.set([]);
      this.ipc.serverLogs(id).then(
        (lines) => this.logs.set(lines),
        () => undefined,
      );
    });
    void this.ipc
      .listen<LogEvent>("mcp://log", (line) => {
        if (line.serverId === this.id()) this.logs.update((all) => [...all, line].slice(-1000));
      })
      .then((stop) => this.destroyRef.onDestroy(stop));
    effect(() => {
      const server = this.server();
      if (server) {
        this.tabs.open({
          id: `server:${server.id}`,
          title: server.name,
          route: `/servers/${server.id}`,
        });
      }
    });
  }

  protected readonly stateSeverity = stateSeverity;

  protected select(section: string | null): void {
    const picked = SERVER_TABS.find((t) => t.id === section);
    if (picked) this.selectedTab.set(picked.id);
  }

  protected async markSeen(changes: DefinitionChanges): Promise<void> {
    this.markingSeen.set(true);
    try {
      await this.definitions.markSeen(changes);
    } catch (error) {
      this.toasts.fail("Could not mark the definitions as seen", error);
    } finally {
      this.markingSeen.set(false);
    }
  }

  protected entries(record: Record<string, string>): [string, string][] {
    return Object.entries(record);
  }

  protected signOut(): Promise<void> {
    return this.connection.signOut(this.id());
  }

  /** Whether the last connection error says that the Azure login is missing. */
  protected readonly azureLoginNeeded = computed(() => needsAzureLogin(this.lastError()));

  /** Runs `az login` (the CLI opens the browser) and connects once the user has signed in. */
  protected async azureLogin(): Promise<void> {
    let tenant: string | null = null;
    if (needsTenant(this.lastError())) {
      tenant = await this.dialogs.prompt(
        "Your tenant requires multi-factor authentication. Enter its tenant ID or domain (for example contoso.onmicrosoft.com).",
        "",
        "Sign in",
      );
      if (tenant === null) return;
    }
    this.azureSigningIn.set(true);
    try {
      await this.ipc.azureLogin(tenant);
    } catch (error) {
      this.toasts.fail("Could not sign in to Azure", error);
      return;
    } finally {
      this.azureSigningIn.set(false);
    }
    this.toasts.success("Signed in to Azure");
    await this.connect();
  }

  protected connect(): Promise<void> {
    return this.connection.connect(this.id());
  }

  protected disconnect(): Promise<void> {
    return this.connection.disconnect(this.id());
  }

  protected async remove(): Promise<void> {
    const server = this.server();
    if (
      !server ||
      !(await this.dialogs.confirm(
        `Delete "${server.name}"? Its history and saved requests are deleted too.`,
        { confirmLabel: "Delete", danger: true },
      ))
    ) {
      return;
    }
    try {
      await this.store.remove(server.id);
      this.tabs.close(`server:${server.id}`);
      this.toasts.success(`Deleted ${server.name}`);
      await this.router.navigateByUrl("/");
    } catch (error) {
      this.toasts.fail("Could not delete the server", error);
    }
  }
}
