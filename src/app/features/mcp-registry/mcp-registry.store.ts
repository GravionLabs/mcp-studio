import { DestroyRef, Injectable, inject, signal } from "@angular/core";
import type { McpRegistryServer } from "../../core/bindings";
import { IpcError, describeError } from "../../core/ipc-error";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { appendServers, tooShort } from "./mcp-registry.model";

/** The pause in typing after which a search goes out. */
export const SEARCH_PAUSE_MS = 400;

/**
 * The servers of the MCP Registry that the page shows. Provided by the page, so nothing is asked
 * before it is opened and nothing is kept after it is left.
 */
@Injectable()
export class McpRegistryStore {
  private readonly ipc = inject(TauriIpcService);

  private readonly _query = signal("");
  private readonly _servers = signal<McpRegistryServer[]>([]);
  private readonly _nextCursor = signal<string | null>(null);
  private readonly _loading = signal(false);
  private readonly _error = signal<string | null>(null);
  private readonly _tooShort = signal(false);
  private readonly _answered = signal(false);
  private readonly _registry = signal<string | null>(null);

  /** The address of the registry the list is of; `null` until it is known. */
  readonly registry = this._registry.asReadonly();
  readonly query = this._query.asReadonly();
  readonly servers = this._servers.asReadonly();
  /** Set while there is a further page. */
  readonly nextCursor = this._nextCursor.asReadonly();
  readonly loading = this._loading.asReadonly();
  /** Why the last request failed. */
  readonly error = this._error.asReadonly();
  readonly tooShort = this._tooShort.asReadonly();
  /** Whether the list holds an answer of the registry: only then an empty one means no match. */
  readonly answered = this._answered.asReadonly();

  /** The search the list belongs to; `null` when the list was dropped. */
  private sent: string | null = null;
  /** Numbers the requests: only the answer to the latest one counts. */
  private latest = 0;
  private timer: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    inject(DestroyRef).onDestroy(() => clearTimeout(this.timer));
  }

  /** Loads the first page of all servers. */
  open(): Promise<void> {
    return this.search("");
  }

  /**
   * Names the registry that is asked. After a change the results and the cursor of the old one are
   * dropped and the same search goes to the new one.
   */
  useRegistry(address: string): void {
    const previous = this._registry();
    this._registry.set(address);
    if (previous === null || previous === address) return;
    clearTimeout(this.timer);
    const term = this._query().trim();
    if (tooShort(term)) this.drop();
    else void this.search(term);
  }

  setQuery(text: string): void {
    this._query.set(text);
    clearTimeout(this.timer);
    const term = text.trim();
    this._tooShort.set(tooShort(term));
    if (tooShort(term)) {
      this.drop();
      return;
    }
    this.timer = setTimeout(() => {
      if (term !== this.sent || this._error()) void this.search(term);
    }, SEARCH_PAUSE_MS);
  }

  /** The next page of the same search. */
  async loadMore(): Promise<void> {
    if (this._nextCursor() && !this._loading()) await this.fetch();
  }

  /** Repeats the request that failed: without a cursor that is the first page. */
  async retry(): Promise<void> {
    if (!this._loading()) await this.fetch();
  }

  private search(term: string): Promise<void> {
    this.drop();
    this.sent = term;
    return this.fetch();
  }

  /** Empties the list; an answer that is still on its way no longer counts. */
  private drop(): void {
    this.latest += 1;
    this.sent = null;
    this._servers.set([]);
    this._nextCursor.set(null);
    this._loading.set(false);
    this._error.set(null);
    this._answered.set(false);
  }

  private async fetch(): Promise<void> {
    const request = ++this.latest;
    this._loading.set(true);
    this._error.set(null);
    try {
      const page = await this.ipc.mcpRegistryList(this.sent || null, this._nextCursor());
      if (request !== this.latest) return;
      this._servers.update((listed) => appendServers(listed, page.servers));
      this._nextCursor.set(page.nextCursor);
      this._answered.set(true);
    } catch (error) {
      if (request !== this.latest) return;
      this._error.set(error instanceof IpcError ? error.detail : describeError(error));
    }
    this._loading.set(false);
  }
}
