import { Injector, runInInjectionContext, signal } from "@angular/core";
import { describe, expect, it } from "vitest";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { EnvironmentsStore } from "../environments/environments.store";
import { ServerConnection } from "./server-connection.service";
import { ServersStore } from "./servers.store";

/** `plain` has no OAuth, `secure` and `other` have it. */
function create(
  answers: {
    oauthStatus?: () => Promise<boolean>;
    oauthSignIn?: () => Promise<void>;
    oauthSignOut?: () => Promise<void>;
    serverConnect?: () => Promise<void>;
    serverDisconnect?: () => Promise<void>;
  } = {},
) {
  const calls: unknown[][] = [];
  const toasts: string[] = [];
  const command =
    <T>(name: string, answer: () => Promise<T>) =>
    (...args: unknown[]): Promise<T> => {
      calls.push([name, ...args]);
      return answer();
    };
  const done = async () => undefined;
  const ipc = {
    oauthStatus: command("oauthStatus", answers.oauthStatus ?? (async () => false)),
    oauthSignIn: command("oauthSignIn", answers.oauthSignIn ?? done),
    oauthSignOut: command("oauthSignOut", answers.oauthSignOut ?? done),
    serverConnect: command("serverConnect", answers.serverConnect ?? done),
    serverDisconnect: command("serverDisconnect", answers.serverDisconnect ?? done),
  };
  const servers = signal(
    new Map([
      ["plain", { oauth: false }],
      ["secure", { oauth: true }],
      ["other", { oauth: true }],
    ]),
  );
  const injector = Injector.create({
    providers: [
      { provide: TauriIpcService, useValue: ipc },
      { provide: ServersStore, useValue: { byId: servers } },
      { provide: EnvironmentsStore, useValue: { activeId: signal("staging") } },
      {
        provide: ToastService,
        useValue: {
          success: (message: string) => toasts.push(message),
          fail: (context: string, error: Error) => toasts.push(`${context}: ${error.message}`),
        },
      },
    ],
  });
  const connection = runInInjectionContext(injector, () => new ServerConnection());
  return { connection, calls, toasts };
}

/** A call the test answers when it wants to. */
function deferred<T = void>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => (resolve = done));
  return { answer: () => promise, resolve };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

const fails = async (): Promise<never> => {
  throw new Error("boom");
};

describe("ServerConnection", () => {
  it("connects a server without OAuth with the active environment", async () => {
    const { connection, calls, toasts } = create();

    await connection.connect("plain");

    expect(calls).toEqual([["serverConnect", "plain", "staging"]]);
    expect(toasts).toEqual([]);
  });

  it("signs in before it connects a server with OAuth, while the state is unknown", async () => {
    const signIn = deferred();
    const { connection, calls, toasts } = create({ oauthSignIn: signIn.answer });

    const connected = connection.connect("secure");
    await settle();
    expect(connection.signingIn("secure")()).toBe(true);
    expect(connection.busy("secure")()).toBe(false);
    signIn.resolve();
    await connected;

    expect(calls).toEqual([
      ["oauthStatus", "secure"],
      ["oauthSignIn", "secure"],
      ["serverConnect", "secure", "staging"],
    ]);
    expect(connection.signedIn("secure")()).toBe(true);
    expect(connection.signingIn("secure")()).toBe(false);
    expect(toasts).toEqual(["Signed in"]);
  });

  it("does not sign in again when already signed in", async () => {
    const { connection, calls } = create({ oauthStatus: async () => true });
    await connection.checkSignIn("secure");

    await connection.connect("secure");

    expect(calls.map(([name]) => name)).toEqual(["oauthStatus", "serverConnect"]);
  });

  it("connects with a stored sign-in that nobody asked for yet, without signing in", async () => {
    const status = deferred<boolean>();
    const { connection, calls, toasts } = create({ oauthStatus: status.answer });

    const connected = connection.connect("secure");
    expect(connection.busy("secure")()).toBe(true);
    await connection.connect("secure");
    status.resolve(true);
    await connected;

    expect(calls.map(([name]) => name)).toEqual(["oauthStatus", "serverConnect"]);
    expect(connection.signedIn("secure")()).toBe(true);
    expect(toasts).toEqual([]);
  });

  it("does not connect when the sign-in fails", async () => {
    const { connection, calls, toasts } = create({ oauthSignIn: fails });
    await connection.checkSignIn("secure");

    await connection.connect("secure");

    expect(calls.map(([name]) => name)).toEqual(["oauthStatus", "oauthSignIn"]);
    expect(connection.signedIn("secure")()).toBe(false);
    expect(connection.signingIn("secure")()).toBe(false);
    expect(toasts).toEqual(["Sign-in failed: boom"]);
  });

  it("ignores a second connect while signing in", async () => {
    const signIn = deferred();
    const { connection, calls } = create({ oauthSignIn: signIn.answer });

    const first = connection.connect("secure");
    await settle();
    await connection.connect("secure");
    signIn.resolve();
    await first;

    expect(calls.map(([name]) => name)).toEqual(["oauthStatus", "oauthSignIn", "serverConnect"]);
  });

  it("ignores connect and disconnect for a busy server, but not for another one", async () => {
    const connect = deferred();
    const { connection, calls } = create({ serverConnect: connect.answer });

    const first = connection.connect("plain");
    expect(connection.busy("plain")()).toBe(true);
    await connection.connect("plain");
    await connection.disconnect("plain");
    await connection.disconnect("other");
    connect.resolve();
    await first;

    expect(calls).toEqual([
      ["serverConnect", "plain", "staging"],
      ["serverDisconnect", "other"],
    ]);
    expect(connection.busy("plain")()).toBe(false);
  });

  it.each([
    ["connect", { serverConnect: fails }, "Could not connect: boom"],
    ["disconnect", { serverDisconnect: fails }, "Could not disconnect: boom"],
  ] as const)("reports a failed %s and is not busy afterwards", async (action, answers, toast) => {
    const { connection, toasts } = create(answers);

    await connection[action]("plain");

    expect(toasts).toEqual([toast]);
    expect(connection.busy("plain")()).toBe(false);
  });

  it("signs out, and keeps the state when that fails", async () => {
    const ok = create({ oauthStatus: async () => true });
    await ok.connection.checkSignIn("secure");
    await ok.connection.signOut("secure");
    expect(ok.connection.signedIn("secure")()).toBe(false);
    expect(ok.toasts).toEqual(["Signed out"]);

    const failing = create({ oauthStatus: async () => true, oauthSignOut: fails });
    await failing.connection.checkSignIn("secure");
    await failing.connection.signOut("secure");
    expect(failing.connection.signedIn("secure")()).toBe(true);
    expect(failing.toasts).toEqual(["Could not sign out: boom"]);
  });

  it("takes a failed status check as not signed in", async () => {
    const { connection } = create({ oauthStatus: fails });

    await connection.checkSignIn("secure");

    expect(connection.signedIn("secure")()).toBe(false);
  });

  it("drops a status answer that arrives after a sign-in", async () => {
    const status = deferred<boolean>();
    const { connection } = create({ oauthStatus: status.answer });

    const checked = connection.checkSignIn("secure");
    await connection.signIn("secure");
    status.resolve(false);
    await checked;

    expect(connection.signedIn("secure")()).toBe(true);
  });
});
