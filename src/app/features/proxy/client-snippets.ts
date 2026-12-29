import { ChangeDetectionStrategy, Component, computed, inject, input, signal } from "@angular/core";
import {
  HxButton,
  HxField,
  HxSelect,
  HxTab,
  HxTabContent,
  HxTabList,
  HxTabPanel,
  HxTabPanels,
  HxTabs,
} from "@gravionlabs/helix-ui";
import { ToastService } from "../../core/toast.service";
import type { ClientKind, SnippetTarget } from "./snippets";
import { CLIENTS, snippetsFor } from "./snippets";

/**
 * The configuration of a client for one server or mock: choose the client, copy the text. Content
 * of the element is shown below the choice of the client.
 */
@Component({
  imports: [
    HxButton,
    HxField,
    HxSelect,
    HxTab,
    HxTabContent,
    HxTabList,
    HxTabPanel,
    HxTabPanels,
    HxTabs,
  ],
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
  /** The chosen tab: the position of its snippet. */
  protected readonly selected = signal("0");

  protected selectClient(id: ClientKind): void {
    this.client.set(id);
    this.selected.set("0");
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
