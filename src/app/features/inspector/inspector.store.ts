import { Injectable, computed, inject, signal } from "@angular/core";
import type {
  MessageFilter,
  MessageRecord,
  ResponseCheck,
  SessionSummary,
} from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import type { MessageFilterState } from "./inspector.model";
import {
  NO_FILTER,
  isServerless,
  matchesFilter,
  mayBeToolResult,
  neighbourMessage,
} from "./inspector.model";

/** Newest messages kept in memory; older ones stay in the database. */
export const MAX_MESSAGES = 5000;

function toBackend(filter: MessageFilterState): MessageFilter {
  return {
    sessionId: filter.sessionId || null,
    serverId: filter.serverId || null,
    method: filter.method || null,
    direction: filter.direction || null,
    errorsOnly: filter.errorsOnly,
    search: filter.search || null,
    limit: 1000,
  };
}

/** The message timeline: a filtered window onto everything recorded, kept current live. */
@Injectable({ providedIn: "root" })
export class InspectorStore {
  private readonly ipc = inject(TauriIpcService);

  private readonly _messages = signal<MessageRecord[]>([]);
  private readonly _filter = signal<MessageFilterState>(NO_FILTER);
  private readonly _selected = signal<number[]>([]);
  private readonly _serverless = signal<ReadonlyMap<string, SessionSummary>>(new Map());
  private readonly _outputChecks = signal<ReadonlyMap<number, ResponseCheck>>(new Map());
  private readonly _reveal = signal<number | null>(null);
  private readonly _searchFocusWanted = signal(false);
  private live: Promise<() => void> | null = null;
  /** Ids whose check was asked for; a recorded message always gets the same answer. */
  private readonly checked = new Set<number>();

  /** Sessions that were looked up because a message without a server named them. */
  private readonly lookedUp = new Set<string>();

  /** `sessionId:jsonrpcId` -> request method, for responses that do not carry one. */
  private readonly methods = new Map<string, string>();

  readonly messages = this._messages.asReadonly();
  readonly filter = this._filter.asReadonly();
  /** The `outputSchema` checks of the messages that were shown, by message id. */
  readonly outputChecks = this._outputChecks.asReadonly();
  /** The sessions without a server (imported, or of a mock) by id, to name them at their messages. */
  readonly serverless = this._serverless.asReadonly();
  /** Ids selected in the list, at most two (the last two clicked). */
  readonly selectedIds = this._selected.asReadonly();
  /** Id of a message the panel has to scroll into view, until it has done so. */
  readonly reveal = this._reveal.asReadonly();
  /** Whether the search field has to get the focus. Kept here: a hidden inspector has no panel yet. */
  readonly searchFocusWanted = this._searchFocusWanted.asReadonly();
  readonly selected = computed(() => {
    const ids = this._selected();
    const last = ids[ids.length - 1];
    return this._messages().find((m) => m.id === last) ?? null;
  });
  readonly comparison = computed(() => {
    const [a, b] = this._selected();
    if (a === undefined || b === undefined) return null;
    const byId = new Map(this._messages().map((m) => [m.id, m]));
    const first = byId.get(a);
    const second = byId.get(b);
    return first && second ? ([first, second] as const) : null;
  });

  requestMethod(message: MessageRecord): string | undefined {
    return message.method ?? this.methods.get(this.key(message.sessionId, message.jsonrpcId));
  }

  /** Checks a message that is shown, once. A check that failed is asked for again next time. */
  async checkOutput(message: MessageRecord): Promise<void> {
    if (this.checked.has(message.id)) return;
    if (!mayBeToolResult(message)) return;
    this.checked.add(message.id);
    try {
      const check = await this.ipc.messageOutputCheck(message.id);
      this._outputChecks.update((checks) => new Map(checks).set(message.id, check));
    } catch {
      this.checked.delete(message.id);
    }
  }

  async load(): Promise<void> {
    const rows = await this.ipc.messagesQuery(toBackend(this._filter()));
    this.methods.clear();
    rows.forEach((row) => this.remember(row));
    this._messages.set(rows);
    this._selected.set([]);
  }

  async setFilter(partial: Partial<MessageFilterState>): Promise<void> {
    // A session and a chosen server can exclude each other: an imported one and one of a mock
    // have no server.
    const leave = partial.serverId ? { sessionId: "" } : {};
    this._filter.update((f) => ({ ...f, ...leave, ...partial }));
    await this.load();
  }

  async loadServerless(): Promise<void> {
    const sessions = await this.ipc.sessionList(null);
    // Added to the known ones: a session may have been imported while the list was read.
    this._serverless.update(
      (known) =>
        new Map([...known, ...sessions.filter(isServerless).map((s) => [s.id, s] as const)]),
    );
  }

  /** Shows the messages of one session, without any other filter. */
  async openSession(sessionId: string): Promise<void> {
    await this.setFilter({ ...NO_FILTER, sessionId });
  }

  /** Imports the file and shows its session. */
  async importSession(path: string): Promise<SessionSummary> {
    const session = await this.ipc.sessionImport(path);
    this._serverless.update((all) => new Map(all).set(session.id, session));
    await this.openSession(session.id);
    return session;
  }

  /** Removes an imported session; a view of it goes back to all messages. */
  async removeSession(sessionId: string): Promise<void> {
    await this.ipc.sessionRemove(sessionId);
    this._serverless.update((all) => new Map([...all].filter(([id]) => id !== sessionId)));
    if (this._filter().sessionId === sessionId) await this.setFilter({ sessionId: "" });
    else await this.load();
  }

  /** Empties the view (the recorded data is kept). New messages continue to arrive. */
  clearView(): void {
    this._messages.set([]);
    this._selected.set([]);
  }

  /** Selects a message; with `additive` the previous selection is kept as comparison partner. */
  select(id: number, additive: boolean): void {
    this._selected.update((ids) => {
      if (!additive) return [id];
      const without = ids.filter((x) => x !== id);
      return [...without, id].slice(-2);
    });
  }

  /** Selects the next (`1`) or previous (`-1`) message of the list, and asks to show it. */
  step(step: 1 | -1): void {
    const next = neighbourMessage(this._messages(), this.selected()?.id ?? null, step);
    if (!next) return;
    this.select(next.id, false);
    this._reveal.set(next.id);
  }

  revealed(): void {
    this._reveal.set(null);
  }

  wantSearchFocus(): void {
    this._searchFocusWanted.set(true);
  }

  searchFocused(): void {
    this._searchFocusWanted.set(false);
  }

  /** Subscribes to `mcp://message` once. */
  startLive(): Promise<() => void> {
    this.live ??= this.ipc.listen<MessageRecord>("mcp://message", (message) =>
      this.receive(message),
    );
    return this.live;
  }

  receive(message: MessageRecord): void {
    this.remember(message);
    this.lookUpSession(message);
    const lookup = (id: string | null, session: string) => this.methods.get(this.key(session, id));
    if (!matchesFilter(message, this._filter(), lookup)) return;
    const withDuration = this.withDuration(message);
    this._messages.update((list) => {
      if (list.some((m) => m.id === message.id)) return list;
      const next = [...list, withDuration];
      return next.length > MAX_MESSAGES ? next.slice(next.length - MAX_MESSAGES) : next;
    });
  }

  /** Shows an exact token count that the backend saved for a message. */
  applyExactCount(id: number, tokens: number): void {
    this._messages.update((list) =>
      list.map((m) => (m.id === id ? { ...m, tokens, tokenSource: "exact" as const } : m)),
    );
  }

  /** Reads the sessions again when a client of a mock starts a new one. */
  private lookUpSession(message: MessageRecord): void {
    const id = message.sessionId;
    if (message.serverId || this._serverless().has(id) || this.lookedUp.has(id)) return;
    this.lookedUp.add(id);
    // After a failure the next message of the session asks again.
    this.loadServerless().catch(() => this.lookedUp.delete(id));
  }

  private withDuration(message: MessageRecord): MessageRecord {
    if (message.method || message.durationMs != null || message.jsonrpcId === null) return message;
    const list = this._messages();
    let request: MessageRecord | undefined;
    for (let i = list.length - 1; i >= 0 && !request; i--) {
      const candidate = list[i];
      if (
        candidate &&
        candidate.sessionId === message.sessionId &&
        candidate.jsonrpcId === message.jsonrpcId &&
        candidate.method !== null &&
        candidate.direction !== message.direction
      ) {
        request = candidate;
      }
    }
    return request ? { ...message, durationMs: Math.max(0, message.ts - request.ts) } : message;
  }

  private remember(message: MessageRecord): void {
    if (message.method && message.jsonrpcId !== null) {
      this.methods.set(this.key(message.sessionId, message.jsonrpcId), message.method);
    }
  }

  private key(sessionId: string, jsonrpcId: string | null): string {
    return `${sessionId}:${jsonrpcId ?? ""}`;
  }
}
