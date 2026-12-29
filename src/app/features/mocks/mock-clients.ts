import { ChangeDetectionStrategy, Component, computed, input, signal } from "@angular/core";
import type { Mock } from "../../core/bindings";
import { ClientSnippets } from "../proxy/client-snippets";
import type { SnippetTarget } from "../proxy/snippets";

/** How a client is connected to one mock, over stdio or HTTP. */
@Component({
  imports: [ClientSnippets],
  selector: "app-mock-clients",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./mock-clients.html",
  styleUrl: "./mock-clients.css",
})
export class MockClients {
  readonly mock = input.required<Mock>();
  readonly proxyBinary = input.required<string | null>();

  protected readonly transport = signal<"stdio" | "http">("stdio");
  protected readonly target = computed<SnippetTarget>(() => ({
    kind: "mock",
    name: this.mock().name,
  }));

  protected selectTransport(event: Event): void {
    this.transport.set((event.target as HTMLSelectElement).value === "http" ? "http" : "stdio");
  }
}
