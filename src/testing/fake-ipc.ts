// The fake `TauriIpcService` of the component specs: canned answers per method, typed like the
// methods of the service, and events a test can send.

import type { Provider } from "@angular/core";
import { TauriIpcService } from "../app/core/tauri-ipc.service";

/** The methods that are commands; `call`, `listen` and `eventSignal` are the plumbing around them. */
type Command = Exclude<keyof TauriIpcService, "call" | "listen" | "eventSignal">;

/**
 * Per command: the value it resolves to, or a function of the arguments that returns it. A function
 * may return a promise, for an answer the test sends later.
 */
export type CannedAnswers = {
  [K in Command]?:
    | Awaited<ReturnType<TauriIpcService[K]>>
    | ((
        ...args: Parameters<TauriIpcService[K]>
      ) => Awaited<ReturnType<TauriIpcService[K]>> | ReturnType<TauriIpcService[K]>);
};

export interface FakeIpc {
  providers: Provider[];
  /** Every command the code under test called, in order. */
  calls: { command: string; args: unknown[] }[];
  /** Commands that were called without a canned answer; they reject. */
  unanswered: string[];
  /** Sends an event to everyone who listens to it. */
  emit(event: string, payload: unknown): void;
}

export function fakeIpc(answers: CannedAnswers): FakeIpc {
  const calls: FakeIpc["calls"] = [];
  const unanswered: string[] = [];
  const handlers = new Map<string, Set<(payload: never) => void>>();

  const listen: TauriIpcService["listen"] = async (event, handler) => {
    const set = handlers.get(event) ?? new Set();
    handlers.set(event, set.add(handler));
    return () => void set.delete(handler);
  };

  const command =
    (name: string) =>
    async (...args: unknown[]): Promise<unknown> => {
      calls.push({ command: name, args });
      if (!Object.hasOwn(answers, name)) {
        unanswered.push(name);
        throw new Error(`fake IPC has no answer for "${name}"`);
      }
      const answer: unknown = answers[name as Command];
      const value =
        typeof answer === "function" ? (answer as (...a: unknown[]) => unknown)(...args) : answer;
      // A copy, so the code under test cannot change the sample data.
      return structuredClone(await value);
    };

  // The real class is never built, so no call can reach Tauri. `call` and `eventSignal` stay
  // missing: a component that starts to use one of them throws.
  const service = Object.fromEntries(
    Object.getOwnPropertyNames(TauriIpcService.prototype)
      .filter((name) => !["constructor", "call", "eventSignal"].includes(name))
      .map((name) => [name, name === "listen" ? listen : command(name)]),
  );

  return {
    providers: [{ provide: TauriIpcService, useValue: service }],
    calls,
    unanswered,
    emit: (event, payload) => handlers.get(event)?.forEach((handler) => handler(payload as never)),
  };
}
