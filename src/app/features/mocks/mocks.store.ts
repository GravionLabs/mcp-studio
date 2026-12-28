import { Injectable, inject, signal } from "@angular/core";
import type { Mock, MockOptions } from "../../core/bindings";
import { TauriIpcService } from "../../core/tauri-ipc.service";

/** The mocks, shared so that one made in the inspector shows up on an open Mocks page. */
@Injectable({ providedIn: "root" })
export class MocksStore {
  private readonly ipc = inject(TauriIpcService);
  private readonly _mocks = signal<Mock[] | null>(null);

  /** Null until they were loaded. */
  readonly mocks = this._mocks.asReadonly();

  async load(): Promise<void> {
    this._mocks.set(await this.ipc.mockList());
  }

  async create(sessionId: string, name: string): Promise<Mock> {
    const mock = await this.ipc.mockCreate(sessionId, name);
    // The mock exists; a list that cannot be loaded is reported by the page that shows it.
    await this.load().catch(() => undefined);
    return mock;
  }

  async setOptions(id: string, options: MockOptions): Promise<void> {
    await this.ipc.mockSetOptions(id, options);
    this._mocks.update(
      (list) => list?.map((mock) => (mock.id === id ? { ...mock, options } : mock)) ?? null,
    );
  }

  async remove(id: string): Promise<void> {
    await this.ipc.mockRemove(id);
  }
}
