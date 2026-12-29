import type { OnInit } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  inject,
  input,
  output,
  signal,
  DestroyRef,
} from "@angular/core";
import {
  HxButton,
  HxDialog,
  HxDialogFooter,
  HxField,
  HxFieldset,
  HxInput,
  HxMessage,
  HxRadio,
  HxSelect,
  HxTooltip,
} from "@gravionlabs/helix-ui";
import type { MaskingRules, SessionExportPreview, SessionSummary } from "../../core/bindings";
import { FileDialogService, fileNameFor } from "../../core/file-dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { describeError } from "../../core/ipc-error";
import { ServersStore } from "../servers/servers.store";
import { describeRules, maskedLines, sessionFileTitle, sessionLabel } from "./inspector.model";

/** How long typing has to pause before the preview is made again. */
export const PREVIEW_DELAY_MS = 300;

/**
 * Exports one session of a server: choose it, add own patterns and paths, see what will be masked,
 * then choose the file. No file is written before that last step.
 */
@Component({
  selector: "app-session-export",
  imports: [
    HxButton,
    HxDialog,
    HxDialogFooter,
    HxField,
    HxFieldset,
    HxInput,
    HxMessage,
    HxRadio,
    HxSelect,
    HxTooltip,
  ],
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

  protected readonly serverId = signal("");
  protected readonly sessions = signal<SessionSummary[] | null>(null);
  protected readonly sessionId = signal("");
  protected readonly preview = signal<SessionExportPreview | null>(null);
  /** Empty until the rules of the last export are loaded; nothing is previewed before. */
  protected readonly rules = signal<MaskingRules | null>(null);
  protected readonly own = computed(() => {
    const rules = this.rules();
    return rules ? describeRules(rules, this.preview()) : null;
  });
  protected readonly ruleKinds = [
    {
      key: "patterns",
      title: "Text patterns (regular expressions)",
      name: "Pattern",
      add: "Add pattern",
    },
    { key: "paths", title: "JSON paths, such as /customers/*/name", name: "Path", add: "Add path" },
  ] as const;
  protected readonly problem = signal("");
  /** Why the rules of the last export could not be loaded; it stays, as nothing can be exported. */
  protected readonly rulesProblem = signal("");
  protected readonly saving = signal(false);
  protected readonly masked = computed(() => {
    const preview = this.preview();
    return preview ? maskedLines(preview.masked) : [];
  });
  protected readonly label = sessionLabel;
  private cancelled = false;
  /** Which preview is wanted; the answer to an older one is dropped. */
  private wanted = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    inject(DestroyRef).onDestroy(() => {
      // However the dialog went away, a file picker that is still open must write nothing.
      this.cancelled = true;
      clearTimeout(this.timer);
    });
  }

  ngOnInit(): void {
    const id = this.initialServerId() || (this.servers.servers()[0]?.id ?? "");
    void this.chooseServer(id);
    void this.loadRules();
  }

  protected async chooseServer(id: string): Promise<void> {
    this.serverId.set(id);
    this.sessions.set(null);
    this.sessionId.set("");
    this.discardPreview();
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
    this.discardPreview();
    this.problem.set("");
    await this.makePreview();
  }

  protected addRule(kind: keyof MaskingRules): void {
    this.changeRules(kind, (values) => [...values, ""]);
  }

  protected editRule(kind: keyof MaskingRules, index: number, event: Event): void {
    const value = (event.target as HTMLInputElement).value;
    this.changeRules(kind, (values) => values.map((old, i) => (i === index ? value : old)));
  }

  protected removeRule(kind: keyof MaskingRules, index: number): void {
    this.changeRules(kind, (values) => values.filter((_, i) => i !== index));
  }

  /** The preview no longer says what the file would hold, so it goes until there is a new one. */
  private changeRules(kind: keyof MaskingRules, change: (values: string[]) => string[]): void {
    this.rules.update((rules) => rules && { ...rules, [kind]: change(rules[kind]) });
    this.discardPreview();
    // With a session chosen, the problem is the one of its preview.
    if (this.sessionId()) this.problem.set("");
    this.timer = setTimeout(() => void this.makePreview(), PREVIEW_DELAY_MS);
  }

  private discardPreview(): void {
    clearTimeout(this.timer);
    this.wanted++;
    this.preview.set(null);
  }

  private async loadRules(): Promise<void> {
    try {
      this.rules.set(await this.ipc.sessionExportRules());
      await this.makePreview();
    } catch (error) {
      this.rulesProblem.set(describeError(error));
    }
  }

  private async makePreview(): Promise<void> {
    const id = this.sessionId();
    const rules = this.rules();
    if (!id || !rules) return;
    const wanted = ++this.wanted;
    try {
      const preview = await this.ipc.sessionExportPreview(id, rules);
      if (this.wanted === wanted) this.preview.set(preview);
    } catch (error) {
      if (this.wanted === wanted) this.problem.set(describeError(error));
    }
  }

  protected async save(): Promise<void> {
    const id = this.sessionId();
    const preview = this.preview();
    const rules = this.rules();
    const session = this.sessions()?.find((s) => s.id === id);
    if (!preview || !rules || !session || this.own()?.blocked || this.saving()) return;
    this.saving.set(true);
    try {
      const name = this.servers.byId().get(this.serverId())?.name ?? "";
      const path = await this.files.pickSavePath(fileNameFor(sessionFileTitle(name, session)));
      // The dialog may have been closed while the file picker was open.
      if (!path || this.cancelled) return;
      await this.ipc.sessionExport(id, preview.lastMessageId, path, rules);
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
}
