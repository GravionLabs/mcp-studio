// The generic part of the browser stand-in for the Tauri backend: an answer per command, events, and
// the record of commands nobody answered. Same idea as the demo backends of nixe and poimen.

declare global {
  /** Commands the app called that the demo backend cannot answer (`window.__demoFailures`). */
  var __demoFailures: string[] | undefined;
}

export type Args = Record<string, unknown>;

/** Computes the answer of one command; may push events through the backend. */
export type Answer = (args: Args, backend: DemoBackend) => unknown;

export type Answers = Record<string, Answer>;

type Handler = (payload: unknown) => void;

export class DemoBackend {
  private readonly handlers = new Map<string, Set<Handler>>();
  private readonly answers: Answers;
  private readonly greetings: Record<string, () => unknown[]>;

  /** `greetings`: events a new subscriber gets right away, such as the state of live sessions. */
  constructor(answers: Answers, greetings: Record<string, () => unknown[]> = {}) {
    this.answers = answers;
    this.greetings = greetings;
  }

  async invoke<T>(command: string, args: Args = {}): Promise<T> {
    const answer = Object.hasOwn(this.answers, command) ? this.answers[command] : undefined;
    if (!answer) {
      (globalThis.__demoFailures ??= []).push(command);
      const message = `demo backend has no answer for command "${command}"`;
      console.error(message);
      throw new Error(message);
    }
    // A copy, so the app cannot change the sample data.
    return structuredClone(await answer(args, this)) as T;
  }

  listen(event: string, handler: Handler): () => void {
    let set = this.handlers.get(event);
    if (!set) this.handlers.set(event, (set = new Set()));
    set.add(handler);
    const greeting = this.greetings[event];
    if (greeting) queueMicrotask(() => greeting().forEach(handler));
    return () => void set.delete(handler);
  }

  emit(event: string, payload: unknown): void {
    for (const handler of this.handlers.get(event) ?? []) handler(payload);
  }
}
