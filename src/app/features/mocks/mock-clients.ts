import { ChangeDetectionStrategy, Component, computed, input, signal } from "@angular/core";
import { HxField, HxSelect } from "@gravionlabs/helix-ui";
import type { Mock } from "../../core/bindings";
import { ClientSnippets } from "../proxy/client-snippets";
import type { SnippetTarget } from "../proxy/snippets";

/** How a client is connected to one mock, over stdio or HTTP. */
@Component({
  imports: [ClientSnippets, HxField, HxSelect],
  selector: "app-mock-clients",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./mock-clients.html",
  styleUrl: "./mock-clients.css",
})
export class MockClients {
  readonly mock = input.required<Mock>();
  readonly proxyBinary = input.required<string | null>();

  protected readonly transports = [
    { label: "stdio", value: "stdio" },
    { label: "HTTP", value: "http" },
  ];
  protected readonly transport = signal<"stdio" | "http">("stdio");
  protected readonly target = computed<SnippetTarget>(() => ({
    kind: "mock",
    name: this.mock().name,
  }));

  protected selectTransport(value: unknown): void {
    this.transport.set(value === "http" ? "http" : "stdio");
  }
}
