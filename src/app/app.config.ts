import type { ApplicationConfig } from "@angular/core";
import { provideBrowserGlobalErrorListeners } from "@angular/core";
import { provideRouter, withComponentInputBinding, withHashLocation } from "@angular/router";
import {
  HX_UPDATE_AUTO_CHECK,
  provideHxSettings,
  provideHxShortcuts,
} from "@gravionlabs/helix-app";
import { provideTauriUpdater } from "@gravionlabs/helix-tauri";
import { provideHxTheme } from "@gravionlabs/helix-ui";
import { routes } from "./app.routes";
import { backendProviders } from "./core/backend-providers";
import { allowsShortcut } from "./core/shortcuts";
import { localStore } from "./core/storage";
import { THEME_STORAGE_KEY, initialColorMode } from "./core/theme.service";

export const appConfig: ApplicationConfig = {
  providers: [
    provideBrowserGlobalErrorListeners(),
    provideRouter(routes, withHashLocation(), withComponentInputBinding()),
    // HxTheme keeps the color mode; its stored state wins, the old key only sets the start value (#341).
    provideHxTheme({ storageKey: THEME_STORAGE_KEY, mode: initialColorMode(localStore()) }),
    // The shared "Appearance" page of the settings view; it uses the same HxTheme as the toolbar (#342).
    provideHxSettings(),
    provideTauriUpdater(),
    // A dialog that waits for an answer keeps the keys to itself, a list or menu its letters.
    provideHxShortcuts({ shouldHandle: (event) => allowsShortcut(event, document) }),
    // The app contacts no server on its own: only a click in the status bar looks for an update.
    { provide: HX_UPDATE_AUTO_CHECK, useValue: () => false },
    ...backendProviders,
  ],
};
