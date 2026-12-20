import type { Provider } from "@angular/core";

/**
 * Providers that replace the Tauri backend. The app has none: the tokens of `ipc.tokens.ts` call
 * Tauri. The `demo` build configuration replaces this file with `src/demo/backend-providers.ts`.
 */
export const backendProviders: Provider[] = [];
