import type { OnInit } from "@angular/core";
import { ChangeDetectionStrategy, Component, computed, inject, input, signal } from "@angular/core";
import { RouterLink } from "@angular/router";
import type { ProxyInfo } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { ClientSnippets } from "./client-snippets";
import type { SnippetTarget } from "./snippets";

/** Explains how to route a real client through MCP Studio so its traffic shows up in the inspector. */
@Component({
  imports: [ClientSnippets, RouterLink],
  selector: "app-proxy-panel",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./proxy-panel.html",
  styleUrl: "./proxy-panel.css",
})
export class ProxyPanel implements OnInit {
  readonly serverName = input.required<string>();
  readonly transport = input.required<"stdio" | "http">();

  private readonly ipc = inject(TauriIpcService);
  private readonly toasts = inject(ToastService);

  protected readonly info = signal<ProxyInfo | null>(null);
  protected readonly url = computed(() => {
    const info = this.info();
    return info
      ? `http://127.0.0.1:${info.httpPort}/mcp/${encodeURIComponent(this.serverName())}`
      : null;
  });
  protected readonly target = computed<SnippetTarget>(() => ({
    kind: "server",
    name: this.serverName(),
  }));

  ngOnInit(): void {
    this.ipc.proxyInfo().then(
      (info) => this.info.set(info),
      (error: unknown) => this.toasts.fail("Could not read the proxy status", error),
    );
  }
}
