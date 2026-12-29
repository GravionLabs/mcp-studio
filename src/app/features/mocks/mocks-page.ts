import type { OnInit } from "@angular/core";
import { ChangeDetectionStrategy, Component, inject, signal } from "@angular/core";
import type { Mock, MockHandshake, ProxyInfo } from "../../core/bindings";
import { RouterLink } from "@angular/router";
import { HxButton } from "@gravionlabs/helix-ui";
import { DialogService } from "../../core/dialog.service";
import { FileDialogService, fileNameFor } from "../../core/file-dialog.service";
import { describeError } from "../../core/ipc-error";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { MockClients } from "./mock-clients";
import { describeHandshake, mockTabId } from "./mocks.model";
import { MocksStore } from "./mocks.store";

/** The mocks with their address and the client configurations; exports, imports and removes them and leads to the options and entries of each. A mock is made in the inspector's session list. */
@Component({
  imports: [HxButton, MockClients, RouterLink],
  selector: "app-mocks-page",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./mocks-page.html",
  styleUrl: "./mocks-page.css",
})
export class MocksPage implements OnInit {
  private readonly ipc = inject(TauriIpcService);
  private readonly store = inject(MocksStore);
  private readonly dialogs = inject(DialogService);
  private readonly files = inject(FileDialogService);
  private readonly toasts = inject(ToastService);
  private readonly tabs = inject(WorkspaceTabsService);

  protected readonly mocks = this.store.mocks;
  protected readonly problem = signal("");
  protected readonly importing = signal(false);
  /** Null until it was read. */
  protected readonly proxy = signal<ProxyInfo | null>(null);

  constructor() {
    this.tabs.open({ id: "mocks", title: "Mocks", route: "/mocks" });
  }

  ngOnInit(): void {
    void this.load();
    this.ipc.proxyInfo().then(
      (info) => this.proxy.set(info),
      (error: unknown) => this.toasts.fail("Could not read the proxy status", error),
    );
  }

  protected handshake(handshake: MockHandshake): string {
    return describeHandshake(handshake);
  }

  protected async copy(url: string): Promise<void> {
    try {
      await navigator.clipboard.writeText(url);
      this.toasts.success("Copied");
    } catch (error) {
      this.toasts.fail("Could not copy", error);
    }
  }

  protected async exportMock(mock: Mock): Promise<void> {
    try {
      const path = await this.files.pickSavePath(fileNameFor(mock.name, "mock.json"));
      if (!path) return;
      await this.ipc.mockExport(mock.id, path);
      this.toasts.success("Mock exported");
    } catch (error) {
      this.toasts.fail("Could not export the mock", error);
    }
  }

  protected async importMock(): Promise<void> {
    if (this.importing()) return;
    this.importing.set(true);
    try {
      const path = await this.files.pickOpenPath(["json"], "Import mock");
      if (!path) return;
      const { name } = await this.store.import(path);
      this.toasts.success(`Mock imported as ${name}`);
    } catch (error) {
      this.toasts.fail("Could not import the mock", error);
    } finally {
      this.importing.set(false);
    }
  }

  protected async remove(mock: Mock): Promise<void> {
    const confirmed = await this.dialogs.confirm(
      `Remove the mock ${mock.name}? The recorded sessions of its clients are removed too.`,
      {
        confirmLabel: "Remove",
        danger: true,
      },
    );
    if (!confirmed) return;
    try {
      await this.store.remove(mock.id);
      this.tabs.close(mockTabId(mock.id));
    } catch (error) {
      this.toasts.fail("Could not remove the mock", error);
    }
    await this.load();
  }

  private async load(): Promise<void> {
    try {
      await this.store.load();
      this.problem.set("");
    } catch (error) {
      this.problem.set(describeError(error));
    }
  }
}
