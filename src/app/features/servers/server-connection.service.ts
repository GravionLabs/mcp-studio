import { Service, type Signal, type WritableSignal, inject, signal } from "@angular/core";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { EnvironmentsStore } from "../environments/environments.store";
import { ServersStore } from "./servers.store";

interface State {
  readonly busy: WritableSignal<boolean>;
  /** `null` while unknown. Only meaningful for servers that use OAuth. */
  readonly signedIn: WritableSignal<boolean | null>;
  readonly signingIn: WritableSignal<boolean>;
  /** Counts what set `signedIn`, so that a late answer to an older question is dropped. */
  version: number;
}

/**
 * How a server is connected, and the sign-in state per server: a server with OAuth signs in first,
 * then connects with the active environment. Failures are reported as toasts.
 */
@Service()
export class ServerConnection {
  private readonly ipc = inject(TauriIpcService);
  private readonly toasts = inject(ToastService);
  private readonly environments = inject(EnvironmentsStore);
  private readonly servers = inject(ServersStore);
  private readonly states = new Map<string, State>();

  /**
   * Whether a connect or disconnect call, or the look-up of the sign-in before a connect, runs. The
   * sign-in itself counts as `signingIn`.
   */
  busy(id: string): Signal<boolean> {
    return this.state(id).busy.asReadonly();
  }

  signedIn(id: string): Signal<boolean | null> {
    return this.state(id).signedIn.asReadonly();
  }

  signingIn(id: string): Signal<boolean> {
    return this.state(id).signingIn.asReadonly();
  }

  /** Asks the backend for the sign-in state; `signedIn` is `null` until it answers. */
  async checkSignIn(id: string): Promise<void> {
    const state = this.state(id);
    const version = ++state.version;
    state.signedIn.set(null);
    if (!this.servers.byId().get(id)?.oauth) return;
    const signedIn = await this.ipc.oauthStatus(id).catch(() => false);
    if (version === state.version) state.signedIn.set(signedIn);
  }

  /** Opens the browser for OAuth sign-in and waits until it is done. Returns whether it worked. */
  async signIn(id: string): Promise<boolean> {
    const state = this.state(id);
    if (state.signingIn()) return false;
    state.signingIn.set(true);
    try {
      await this.ipc.oauthSignIn(id);
      state.version++;
      state.signedIn.set(true);
      this.toasts.success("Signed in");
      return true;
    } catch (error) {
      this.toasts.fail("Sign-in failed", error);
      return false;
    } finally {
      state.signingIn.set(false);
    }
  }

  async signOut(id: string): Promise<void> {
    const state = this.state(id);
    try {
      await this.ipc.oauthSignOut(id);
      state.version++;
      state.signedIn.set(false);
      this.toasts.success("Signed out");
    } catch (error) {
      this.toasts.fail("Could not sign out", error);
    }
  }

  /** Does nothing while the server is busy or signing in. */
  async connect(id: string): Promise<void> {
    const state = this.state(id);
    if (state.busy() || state.signingIn()) return;
    const needsSignIn = this.servers.byId().get(id)?.oauth && state.signedIn() !== true;
    if (needsSignIn && !(await this.hasStoredSignIn(state, id)) && !(await this.signIn(id))) return;
    await this.whileBusy(state, "Could not connect", () =>
      this.ipc.serverConnect(id, this.environments.activeId()),
    );
  }

  /** Does nothing while the server is busy. */
  async disconnect(id: string): Promise<void> {
    await this.whileBusy(this.state(id), "Could not disconnect", () =>
      this.ipc.serverDisconnect(id),
    );
  }

  /**
   * Whether a server whose sign-in state nobody asked for yet, as its page does, is signed in
   * already. The server counts as busy meanwhile.
   */
  private async hasStoredSignIn(state: State, id: string): Promise<boolean> {
    if (state.signedIn() === false) return false;
    state.busy.set(true);
    try {
      const signedIn = await this.ipc.oauthStatus(id).catch(() => false);
      if (signedIn) {
        state.version++;
        state.signedIn.set(true);
      }
      return signedIn;
    } finally {
      state.busy.set(false);
    }
  }

  private async whileBusy(state: State, failure: string, call: () => Promise<unknown>) {
    if (state.busy()) return;
    state.busy.set(true);
    try {
      await call();
    } catch (error) {
      this.toasts.fail(failure, error);
    } finally {
      state.busy.set(false);
    }
  }

  private state(id: string): State {
    let state = this.states.get(id);
    if (!state) {
      state = {
        busy: signal(false),
        signedIn: signal<boolean | null>(null),
        signingIn: signal(false),
        version: 0,
      };
      this.states.set(id, state);
    }
    return state;
  }
}
