import type { ElementRef, OnInit } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  inject,
  output,
  signal,
  viewChild,
  afterNextRender,
} from "@angular/core";
import type { SessionSummary } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { describeError } from "../../core/ipc-error";
import { importedMark, sessionLabel } from "./inspector.model";
import { InspectorStore } from "./inspector.store";

/**
 * All sessions, recorded and imported: opens one in the inspector, makes a mock of one, removes an
 * imported one.
 */
@Component({
  selector: "app-session-list",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./session-list.html",
  styleUrl: "./session-export.css",
})
export class SessionList implements OnInit {
  /** The id of the session to show. */
  readonly opened = output<string>();
  readonly closed = output();

  private readonly ipc = inject(TauriIpcService);
  private readonly store = inject(InspectorStore);
  private readonly dialogs = inject(DialogService);
  private readonly toasts = inject(ToastService);
  private readonly dialog = viewChild.required<ElementRef<HTMLElement>>("dialog");

  protected readonly sessions = signal<SessionSummary[] | null>(null);
  protected readonly problem = signal("");
  protected readonly label = sessionLabel;
  protected readonly mark = importedMark;

  constructor() {
    afterNextRender(() => this.dialog().nativeElement.focus());
  }

  ngOnInit(): void {
    void this.load();
  }

  protected async createMock(session: SessionSummary): Promise<void> {
    const name = await this.dialogs.prompt("Name of the mock", "", "Create");
    if (name === null) return;
    try {
      const mock = await this.ipc.mockCreate(session.id, name);
      this.toasts.success(`Mock ${mock.name} is served at ${mock.url}`);
    } catch (error) {
      this.toasts.fail("Could not create the mock", error);
    }
  }

  protected async remove(session: SessionSummary): Promise<void> {
    const confirmed = await this.dialogs.confirm(
      `Remove the session imported from ${session.fileName ?? ""}? The file stays.`,
      { confirmLabel: "Remove", danger: true },
    );
    if (!confirmed) return;
    try {
      await this.store.removeSession(session.id);
    } catch (error) {
      this.toasts.fail("Could not remove the session", error);
    }
    await this.load();
  }

  private async load(): Promise<void> {
    try {
      this.sessions.set(await this.ipc.sessionList(null));
      this.problem.set("");
    } catch (error) {
      this.problem.set(describeError(error));
    }
  }
}
