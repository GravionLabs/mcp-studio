import { ChangeDetectionStrategy, Component, computed, inject, input, signal } from "@angular/core";
import { ToastService } from "../../core/toast.service";
import { Tab, TabList, TabPanel } from "../../ui/tablist/tablist";
import type { ClientKind, SnippetTarget } from "./snippets";
import { CLIENTS, snippetsFor } from "./snippets";

/**
 * The configuration of a client for one server or mock: choose the client, copy the text. Content
 * of the element is shown below the choice of the client.
 */
@Component({
  imports: [TabList, Tab, TabPanel],
  selector: "app-client-snippets",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./client-snippets.html",
  styleUrl: "./client-snippets.css",
})
export class ClientSnippets {
  readonly target = input.required<SnippetTarget>();
  readonly transport = input.required<"stdio" | "http">();
  readonly proxyBinary = input.required<string | null>();
  readonly url = input.required<string | null>();
  /** Names the tab list; unique on the page. */
  readonly group = input.required<string>();

  private readonly toasts = inject(ToastService);

  protected readonly clients = CLIENTS;
  protected readonly client = signal<ClientKind>("claude");
  protected readonly snippets = computed(() =>
    snippetsFor(
      {
        target: this.target(),
        transport: this.transport(),
        proxyBinary: this.proxyBinary(),
        proxyUrl: this.url(),
      },
      this.client(),
    ),
  );
  protected readonly selected = signal(0);
  protected readonly current = computed(
    () => this.snippets()[this.selected()] ?? this.snippets()[0],
  );

  protected selectClient(event: Event): void {
    const id = (event.target as HTMLSelectElement).value;
    const known = CLIENTS.find((c) => c.id === id);
    if (known) {
      this.client.set(known.id);
      this.selected.set(0);
    }
  }

  protected async copy(text: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(text);
      this.toasts.success("Copied");
    } catch (error) {
      this.toasts.fail("Could not copy", error);
    }
  }
}
