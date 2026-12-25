import type { OnInit } from "@angular/core";
import { ChangeDetectionStrategy, Component, inject, signal } from "@angular/core";
import type { Mock, MockHandshake } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { describeError } from "../../core/ipc-error";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { describeHandshake } from "./mocks.model";

/** The mocks with their address; removes them. A mock is made in the inspector's session list. */
@Component({
  selector: "app-mocks-page",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./mocks-page.html",
  styleUrl: "./mocks-page.css",
})
export class MocksPage implements OnInit {
  private readonly ipc = inject(TauriIpcService);
  private readonly dialogs = inject(DialogService);
  private readonly toasts = inject(ToastService);

  protected readonly mocks = signal<Mock[] | null>(null);
  protected readonly problem = signal("");

  constructor() {
    inject(WorkspaceTabsService).open({ id: "mocks", title: "Mocks", route: "/mocks" });
  }

  ngOnInit(): void {
    void this.load();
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

  protected async remove(mock: Mock): Promise<void> {
    const confirmed = await this.dialogs.confirm(`Remove the mock ${mock.name}?`, {
      confirmLabel: "Remove",
      danger: true,
    });
    if (!confirmed) return;
    try {
      await this.ipc.mockRemove(mock.id);
    } catch (error) {
      this.toasts.fail("Could not remove the mock", error);
    }
    await this.load();
  }

  private async load(): Promise<void> {
    try {
      this.mocks.set(await this.ipc.mockList());
      this.problem.set("");
    } catch (error) {
      this.problem.set(describeError(error));
    }
  }
}
