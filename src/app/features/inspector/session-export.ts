import type { ElementRef, OnInit } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  input,
  output,
  signal,
  viewChild,
  afterNextRender,
} from "@angular/core";
import type { SessionExportPreview, SessionSummary } from "../../core/bindings";
import { FileDialogService, fileNameFor } from "../../core/file-dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { describeError } from "../../core/ipc-error";
import { ServersStore } from "../servers/servers.store";
import { maskedLines, sessionFileTitle, sessionLabel } from "./inspector.model";

/**
 * Exports one session of a server: choose it, see what will be masked, then choose the file.
 * Nothing is written before that last step.
 */
@Component({
  selector: "app-session-export",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./session-export.html",
  styleUrl: "./session-export.css",
})
export class SessionExport implements OnInit {
  /** The server offered first; empty for the first one. */
  readonly initialServerId = input("");
  readonly closed = output();

  protected readonly servers = inject(ServersStore);
  private readonly ipc = inject(TauriIpcService);
  private readonly files = inject(FileDialogService);
  private readonly toasts = inject(ToastService);
  private readonly dialog = viewChild.required<ElementRef<HTMLElement>>("dialog");

  protected readonly serverId = signal("");
  protected readonly sessions = signal<SessionSummary[] | null>(null);
  protected readonly sessionId = signal("");
  protected readonly preview = signal<SessionExportPreview | null>(null);
  protected readonly problem = signal("");
  protected readonly saving = signal(false);
  protected readonly masked = computed(() => {
    const preview = this.preview();
    return preview ? maskedLines(preview.masked) : [];
  });
  protected readonly label = sessionLabel;
  private cancelled = false;

  constructor() {
    afterNextRender(() => this.dialog().nativeElement.focus());
  }

  ngOnInit(): void {
    const id = this.initialServerId() || (this.servers.servers()[0]?.id ?? "");
    void this.chooseServer(id);
  }

  protected async chooseServer(id: string): Promise<void> {
    this.serverId.set(id);
    this.sessions.set(null);
    this.sessionId.set("");
    this.preview.set(null);
    this.problem.set("");
    if (!id) {
      this.sessions.set([]);
      return;
    }
    try {
      const sessions = await this.ipc.sessionList(id);
      // Another server may have been chosen in the meantime.
      if (this.serverId() === id) this.sessions.set(sessions);
    } catch (error) {
      if (this.serverId() === id) this.problem.set(describeError(error));
    }
  }

  protected async chooseSession(id: string): Promise<void> {
    this.sessionId.set(id);
    this.preview.set(null);
    this.problem.set("");
    try {
      const preview = await this.ipc.sessionExportPreview(id);
      if (this.sessionId() === id) this.preview.set(preview);
    } catch (error) {
      if (this.sessionId() === id) this.problem.set(describeError(error));
    }
  }

  protected async save(): Promise<void> {
    const id = this.sessionId();
    const preview = this.preview();
    const session = this.sessions()?.find((s) => s.id === id);
    if (!preview || !session || this.saving()) return;
    this.saving.set(true);
    try {
      const name = this.servers.byId().get(this.serverId())?.name ?? "";
      const path = await this.files.pickSavePath(fileNameFor(sessionFileTitle(name, session)));
      // The dialog may have been closed while the file picker was open.
      if (!path || this.cancelled) return;
      await this.ipc.sessionExport(id, preview.lastMessageId, path);
      this.toasts.success("Session exported");
      this.close();
    } catch (error) {
      this.toasts.fail("Could not export the session", error);
    } finally {
      this.saving.set(false);
    }
  }

  protected close(): void {
    this.cancelled = true;
    this.closed.emit();
  }

  protected value(event: Event): string {
    return (event.target as HTMLSelectElement).value;
  }
}
