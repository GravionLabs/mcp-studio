import type { ApplicationConfig } from "@angular/core";
import { provideBrowserGlobalErrorListeners } from "@angular/core";
import { provideRouter, withComponentInputBinding, withHashLocation } from "@angular/router";
import { provideHxTheme } from "@gravionlabs/helix-ui";
import { routes } from "./app.routes";
import { localStore } from "./core/storage";
import { THEME_STORAGE_KEY, initialColorMode } from "./core/theme.service";

export const appConfig: ApplicationConfig = {
  providers: [
    provideBrowserGlobalErrorListeners(),
    provideRouter(routes, withHashLocation(), withComponentInputBinding()),
    // HxTheme keeps the color mode; its stored state wins, the old key only sets the start value (#341).
    provideHxTheme({ storageKey: THEME_STORAGE_KEY, mode: initialColorMode(localStore()) }),
  ],
};
