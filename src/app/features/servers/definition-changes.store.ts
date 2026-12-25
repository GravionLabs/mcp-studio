import { Injectable, inject, signal } from "@angular/core";
import type { DefinitionChanges, ToolDefinitionsEvent } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";

/** The changed tool definitions the user has not seen, by server. Rust is the source of truth. */
@Injectable({ providedIn: "root" })
export class DefinitionChangesStore {
  private readonly ipc = inject(TauriIpcService);
  private readonly _byServer = signal<ReadonlyMap<string, DefinitionChanges>>(new Map());
  private latestLoad = 0;
  private started: Promise<void> | null = null;

  readonly byServer = this._byServer.asReadonly();

  /** Listens for new changes and loads the stored ones. Started once at app start. */
  start(): Promise<void> {
    this.started ??= this.ipc
      .listen<ToolDefinitionsEvent>("mcp://tool-definitions", () => {
        this.load().catch(() => undefined);
      })
      .then(() => this.load());
    return this.started;
  }

  async load(): Promise<void> {
    const load = ++this.latestLoad;
    const all = await this.ipc.toolDefinitionChanges();
    // An older answer that arrives late must not replace a newer one.
    if (load === this.latestLoad) this._byServer.set(new Map(all.map((c) => [c.serverId, c])));
  }

  /** Marks the definitions of `changes` as seen: those, not what arrived since. */
  async markSeen(changes: DefinitionChanges): Promise<void> {
    await this.ipc.toolDefinitionsSeen(changes.serverId, changes.shown);
    await this.load();
  }
}
