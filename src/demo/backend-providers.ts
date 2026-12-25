// Takes the place of `src/app/core/backend-providers.ts` in the `demo` build (angular.json).

import type { Provider } from "@angular/core";
import { FileDialogService } from "../app/core/file-dialog.service";
import { BASELINE_DIALOG_TITLE } from "../app/features/servers/baseline.model";
import type { InvokeFn, ListenFn } from "../app/core/ipc.tokens";
import { IPC_INVOKE, IPC_LISTEN } from "../app/core/ipc.tokens";
import { createDemoBackend } from "./answers";

const BASELINE_PATH = "/home/demo/server.baseline.json";

/** A new demo backend per call, so every app (and every test) starts from the same data. */
export function demoProviders(): Provider[] {
  const backend = createDemoBackend();
  const invoke: InvokeFn = <T>(command: string, args?: Record<string, unknown>) =>
    backend.invoke<T>(command, args);
  const listen: ListenFn = async <T>(event: string, handler: (payload: T) => void) =>
    backend.listen(event, handler as (payload: unknown) => void);
  // A browser has no native file pickers: every pick counts as cancelled, except those of a
  // baseline, which get a sample path so that the comparison can be seen.
  const files: Pick<FileDialogService, "pickSavePath" | "pickOpenPath"> = {
    pickSavePath: async (name) => (name.endsWith(".baseline.json") ? BASELINE_PATH : null),
    pickOpenPath: async (_extensions, title) =>
      title === BASELINE_DIALOG_TITLE ? BASELINE_PATH : null,
  };
  return [
    { provide: IPC_INVOKE, useValue: invoke },
    { provide: IPC_LISTEN, useValue: listen },
    { provide: FileDialogService, useValue: files },
  ];
}

export const backendProviders: Provider[] = demoProviders();
