import { Service, signal } from "@angular/core";

/** The tool playground that is on screen, as far as a command needs it. */
export interface OpenPlayground {
  /** Whether a call can start now: the input is ready and none runs. */
  canRun(): boolean;
  run(): void;
}

/** Stands between the command that runs a tool and the playground that is open. */
@Service()
export class PlaygroundRunner {
  private readonly open = signal<OpenPlayground | null>(null);
  readonly current = this.open.asReadonly();

  set(playground: OpenPlayground): void {
    this.open.set(playground);
  }

  /** Forgets the playground, unless another one took its place in the meantime. */
  clear(playground: OpenPlayground): void {
    if (this.open() === playground) this.open.set(null);
  }
}
