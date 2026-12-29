import type { OnInit } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  signal,
  untracked,
} from "@angular/core";
import { Router } from "@angular/router";
import { HxButton, HxEmptyState, HxInput, HxMessage, HxTag } from "@gravionlabs/helix-ui";
import type { McpRegistryDraft, McpRegistryPackage } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { ServerDraft } from "../servers/server-draft";
import { draftToForm } from "../servers/server-form.model";
import { ServersStore } from "../servers/servers.store";
import { McpRegistrySettings } from "../settings/mcp-registry-settings";
import { MIN_SEARCH, describePackage, isHttps } from "./mcp-registry.model";
import { McpRegistryStore } from "./mcp-registry.store";

/** Browse registry: the servers of the MCP Registry, a search and the details of one. */
@Component({
  selector: "app-mcp-registry-page",
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HxButton, HxEmptyState, HxInput, HxMessage, HxTag],
  providers: [McpRegistryStore],
  templateUrl: "./mcp-registry-page.html",
  styleUrl: "./mcp-registry-page.css",
})
export class McpRegistryPage implements OnInit {
  protected readonly store = inject(McpRegistryStore);
  private readonly ipc = inject(TauriIpcService);
  private readonly toasts = inject(ToastService);
  private readonly router = inject(Router);
  private readonly servers = inject(ServersStore);
  private readonly serverDraft = inject(ServerDraft);
  private readonly settings = inject(McpRegistrySettings);

  protected readonly minSearch = MIN_SEARCH;
  protected readonly isHttps = isHttps;
  private readonly selectedName = signal<string | null>(null);
  protected readonly selected = computed(
    () => this.store.servers().find((server) => server.name === this.selectedName()) ?? null,
  );

  constructor() {
    inject(WorkspaceTabsService).open({
      id: "mcp-registry",
      title: "Browse registry",
      route: "/servers/registry",
    });
    effect(() => {
      const address = this.settings.address();
      if (address !== null) untracked(() => this.store.useRegistry(address));
    });
  }

  ngOnInit(): void {
    void this.settings.load();
    void this.store.open();
  }

  protected search(event: Event): void {
    this.store.setQuery((event.target as HTMLInputElement).value);
  }

  protected select(name: string): void {
    this.selectedName.set(name);
  }

  protected line(pack: McpRegistryPackage): string {
    return describePackage(pack);
  }

  /** Opens the filled server form. Nothing is saved or started before the user does it there. */
  protected add(draft: McpRegistryDraft): void {
    const names = this.servers.servers().map((server) => server.name);
    this.serverDraft.offer(draftToForm(draft, names));
    void this.router.navigateByUrl("/servers/new");
  }

  protected async openLink(url: string): Promise<void> {
    try {
      await this.ipc.mcpRegistryOpenLink(url);
    } catch (error) {
      this.toasts.fail("Could not open the link", error);
    }
  }
}
