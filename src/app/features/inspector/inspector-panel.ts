import type { ElementRef, OnInit } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  afterRenderEffect,
  computed,
  effect,
  inject,
  signal,
  untracked,
  viewChild,
} from "@angular/core";
import { RouterLink } from "@angular/router";
import { HxButton, HxCheckbox, HxInput, HxListRow, HxSelect } from "@gravionlabs/helix-ui";
import type { MessageRecord, SessionUsage } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { JsonDiffView } from "../../ui/json-diff/json-diff-view";
import { JsonView } from "../../ui/json-view/json-view";
import { VirtualList } from "../../ui/virtual-list/virtual-list";
import { ServersStore } from "../servers/servers.store";
import {
  describeResponseCheck,
  detailActions,
  formatBytes,
  formatClock,
  formatTokens,
  labelFor,
  matchMark,
  outputMark,
  prettyPayload,
  sessionSource,
  tokenSourceHint,
} from "./inspector.model";
import { InspectorStore } from "./inspector.store";
import { SessionExport } from "./session-export";
import { SessionList } from "./session-list";
import { FileDialogService } from "../../core/file-dialog.service";
import { callCost, formatCost, messageCost } from "../prices/prices.model";
import { PricesStore } from "../prices/prices.store";

const METHODS = [
  "server/discover",
  "initialize",
  "tools/list",
  "tools/call",
  "resources/list",
  "resources/read",
  "prompts/list",
  "prompts/get",
  "ping",
];

const METHOD_OPTIONS = [
  { value: "", label: "Any method" },
  ...METHODS.map((method) => ({ value: method, label: method })),
];

const DIRECTION_OPTIONS = [
  { value: "", label: "Both directions" },
  { value: "out", label: "Requests we send" },
  { value: "in", label: "Received" },
];

/** Right column: every JSON-RPC message of every session, live. */
@Component({
  selector: "app-inspector-panel",
  imports: [
    VirtualList,
    JsonView,
    JsonDiffView,
    RouterLink,
    SessionExport,
    SessionList,
    HxButton,
    HxCheckbox,
    HxInput,
    HxListRow,
    HxSelect,
  ],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./inspector-panel.html",
  styleUrl: "./inspector-panel.css",
})
export class InspectorPanel implements OnInit {
  protected readonly store = inject(InspectorStore);
  protected readonly servers = inject(ServersStore);
  private readonly toasts = inject(ToastService);
  private readonly ipc = inject(TauriIpcService);
  private readonly prices = inject(PricesStore);
  private readonly files = inject(FileDialogService);
  private readonly list = viewChild(VirtualList);
  private readonly search = viewChild.required<ElementRef<HTMLInputElement>>("search");

  protected readonly methodOptions = METHOD_OPTIONS;
  protected readonly directionOptions = DIRECTION_OPTIONS;
  protected readonly serverOptions = computed(() => [
    { value: "", label: "All servers" },
    ...this.servers.servers().map((server) => ({ value: server.id, label: server.name })),
  ]);
  protected readonly needsModel = this.prices.needsModel;
  /** Totals of the selected message's session. */
  protected readonly usage = signal<SessionUsage | null>(null);
  protected readonly follow = signal(true);
  /** The messages that have a row in the list. */
  protected readonly shown = signal<readonly MessageRecord[]>([]);
  protected readonly compareOpen = signal(false);
  protected readonly exportOpen = signal(false);
  protected readonly sessionsOpen = signal(false);
  protected readonly importing = signal(false);
  /** The session the list is limited to; one of a server is not named. */
  protected readonly openedSession = computed(() => {
    const id = this.store.filter().sessionId;
    if (!id) return null;
    const session = this.store.serverless().get(id);
    return session ? sessionSource(session) : "one session";
  });
  protected readonly actions = computed(() => {
    const message = this.store.selected();
    return new Set(message ? detailActions(message) : []);
  });
  /** The server the export dialog starts with: the filtered one, else the selected message's. */
  protected readonly exportServerId = computed(
    () => this.store.filter().serverId || (this.store.selected()?.serverId ?? ""),
  );
  protected readonly ignoreId = signal(true);
  protected readonly compared = computed(() => {
    const pair = this.store.comparison();
    if (!pair) return null;
    const parse = (message: MessageRecord): unknown => {
      try {
        return JSON.parse(message.payload);
      } catch {
        return message.payload;
      }
    };
    return { left: pair[0], right: pair[1], leftJson: parse(pair[0]), rightJson: parse(pair[1]) };
  });
  protected readonly selectedIds = computed(() => new Set(this.store.selectedIds()));
  protected readonly detail = computed(() => {
    const message = this.store.selected();
    return message ? { message, text: prettyPayload(message.payload) } : null;
  });
  protected readonly detailCheck = computed(() => {
    const message = this.store.selected();
    return message ? describeResponseCheck(this.store.outputChecks().get(message.id)) : null;
  });

  constructor() {
    // After the render: the detail of the selection changes the height of the list.
    afterRenderEffect(() => {
      const id = this.store.reveal();
      if (id === null) return;
      untracked(() => {
        const index = this.store.messages().findIndex((message) => message.id === id);
        if (index >= 0) this.list()?.scrollToIndex(index);
        this.store.revealed();
      });
    });
    afterRenderEffect(() => {
      if (!this.store.searchFocusWanted()) return;
      const field = this.search().nativeElement;
      untracked(() => this.store.searchFocused());
      // A closing palette first gives the focus back to where it was; the field takes it after that.
      setTimeout(() => field.focus());
    });
    void this.prices.load().catch(() => undefined);
    // Only messages that are shown are checked: the rows of the list and the selected one.
    effect(() => {
      const selected = this.store.selected();
      const shown = this.shown();
      for (const message of selected ? [...shown, selected] : shown) {
        void this.store.checkOutput(message);
      }
    });
    effect(() => {
      const selected = this.store.selected();
      const model = this.prices.activeModel();
      if (!selected) {
        this.usage.set(null);
        return;
      }
      this.ipc.sessionUsage(selected.sessionId, model).then(
        (usage) => this.usage.set(usage),
        () => this.usage.set(null),
      );
    });
  }

  ngOnInit(): void {
    this.store
      .startLive()
      .then(() => this.store.load())
      .catch((error: unknown) => this.toasts.fail("Could not load messages", error));
    this.store
      .loadServerless()
      .catch((error: unknown) => this.toasts.fail("Could not load the sessions", error));
  }

  /** The origin and the source of a message whose session has no server, or null. */
  protected serverless(message: MessageRecord): { origin: string; source: string } | null {
    const session = this.store.serverless().get(message.sessionId);
    return session ? { origin: session.origin, source: sessionSource(session) } : null;
  }

  protected async importSession(): Promise<void> {
    if (this.importing()) return;
    this.importing.set(true);
    try {
      const path = await this.files.pickOpenPath(["json"], "Import session");
      if (!path) return;
      await this.store.importSession(path);
      this.toasts.success("Session imported");
    } catch (error) {
      this.toasts.fail("Could not import the session", error);
    } finally {
      this.importing.set(false);
    }
  }

  protected showAll(): void {
    this.setFilter({ sessionId: "" });
  }

  protected openSession(id: string): void {
    this.sessionsOpen.set(false);
    this.store
      .openSession(id)
      .catch((error: unknown) => this.toasts.fail("Could not open the session", error));
  }

  protected label(message: MessageRecord) {
    return labelFor(message, this.store.requestMethod(message));
  }

  protected matchMark = matchMark;
  protected clock = formatClock;
  protected bytes = formatBytes;
  protected tokens = formatTokens;
  protected tokenHint = tokenSourceHint;
  protected formatCost = formatCost;
  protected readonly counting = signal(false);

  protected mark(message: MessageRecord): string | null {
    return outputMark(this.store.outputChecks().get(message.id));
  }

  /** Replaces the estimate with the provider's exact count. Sends the content to Anthropic. */
  protected async countExactly(message: MessageRecord): Promise<void> {
    this.counting.set(true);
    try {
      const tokens = await this.ipc.messageCountExact(message.id);
      this.store.applyExactCount(message.id, tokens);
    } catch (error) {
      this.toasts.fail("Could not count tokens exactly", error);
    } finally {
      this.counting.set(false);
    }
  }

  /** Cost of one message at the chosen model's price, as text. */
  protected cost(message: MessageRecord): string | null {
    const cost = messageCost(message, this.prices.activePrice());
    return cost ? formatCost(cost) : null;
  }

  /** Cost of the whole tool call a message belongs to (arguments and result), as text. */
  protected callCost(message: MessageRecord): string | null {
    if (this.store.requestMethod(message) !== "tools/call") return null;
    const cost = callCost(this.store.messages(), message, this.prices.activePrice());
    return cost ? formatCost(cost) : null;
  }

  protected totalTokens(usage: SessionUsage): number {
    return usage.argumentTokens + usage.resultTokens + usage.definitionTokens;
  }

  protected trackById = (message: MessageRecord) => message.id;

  protected serverName(id: string): string {
    return this.servers.byId().get(id)?.name ?? "";
  }

  protected value(event: Event): string {
    return (event.target as HTMLInputElement).value;
  }

  protected setFilter(partial: Parameters<InspectorStore["setFilter"]>[0]): void {
    this.store
      .setFilter(partial)
      .catch((error: unknown) => this.toasts.fail("Could not filter", error));
  }

  protected click(message: MessageRecord, event: MouseEvent): void {
    this.store.select(message.id, event.ctrlKey || event.metaKey || event.shiftKey);
  }

  protected closeCompare(): void {
    this.compareOpen.set(false);
  }

  protected onBottom(atBottom: boolean): void {
    this.follow.set(atBottom);
  }

  protected jumpToEnd(): void {
    this.follow.set(true);
    this.list()?.scrollToEnd();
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
