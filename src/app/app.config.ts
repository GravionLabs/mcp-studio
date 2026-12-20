import type { ApplicationConfig } from "@angular/core";
import { provideBrowserGlobalErrorListeners } from "@angular/core";
import { provideRouter, withComponentInputBinding, withHashLocation } from "@angular/router";
import { provideHxSettings } from "@gravionlabs/helix-app";
import { provideHxTheme } from "@gravionlabs/helix-ui";
import { routes } from "./app.routes";
import { backendProviders } from "./core/backend-providers";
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
    ...backendProviders,
  ],
};
