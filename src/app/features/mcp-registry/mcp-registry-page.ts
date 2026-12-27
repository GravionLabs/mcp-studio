import type { OnInit } from "@angular/core";
import { ChangeDetectionStrategy, Component, computed, inject, signal } from "@angular/core";
import type { McpRegistryPackage } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { MIN_SEARCH, describePackage, isHttps } from "./mcp-registry.model";
import { McpRegistryStore } from "./mcp-registry.store";

/** Browse registry: the servers of the MCP Registry, a search and the details of one. */
@Component({
  selector: "app-mcp-registry-page",
  changeDetection: ChangeDetectionStrategy.OnPush,
  providers: [McpRegistryStore],
  templateUrl: "./mcp-registry-page.html",
  styleUrl: "./mcp-registry-page.css",
})
export class McpRegistryPage implements OnInit {
  protected readonly store = inject(McpRegistryStore);
  private readonly ipc = inject(TauriIpcService);
  private readonly toasts = inject(ToastService);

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
  }

  ngOnInit(): void {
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

  protected async openLink(url: string): Promise<void> {
    try {
      await this.ipc.mcpRegistryOpenLink(url);
    } catch (error) {
      this.toasts.fail("Could not open the link", error);
    }
  }
}
