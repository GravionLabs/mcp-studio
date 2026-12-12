import { Injectable, computed, inject } from "@angular/core";
import { HxTheme, type HxColorMode } from "@gravionlabs/helix-ui";
import type { KeyValueStore } from "./storage";

export type Theme = "dark" | "light";

/** Where `HxTheme` keeps the color mode (and the other theme choices) since #341. */
export const THEME_STORAGE_KEY = "mcp-studio.hx-theme";
/** Where the theme was kept before #341; read once as the start value, never written again. */
export const LEGACY_THEME_STORAGE_KEY = "mcp-studio.theme";

/**
 * The color mode `HxTheme` starts with when it has no stored state of its own: the choice under the old key,
 * dark when it holds anything but `light` or `dark` (dark was the default).
 */
export function initialColorMode(store: KeyValueStore): Theme {
  return store.get(LEGACY_THEME_STORAGE_KEY) === "light" ? "light" : "dark";
}

/** The app's view of the color mode, a thin adapter over `HxTheme`, which stores it. */
@Injectable({ providedIn: "root" })
export class ThemeService {
  private readonly hx = inject(HxTheme);

  /** The chosen mode, `system` included. */
  readonly mode = this.hx.mode;
  /** Whether dark is shown; in the mode `system` it follows the OS setting. */
  readonly isDark = computed(() => this.hx.dark());
  /** The scheme shown, the mode `system` resolved. */
  readonly theme = computed<Theme>(() => (this.isDark() ? "dark" : "light"));

  setMode(mode: HxColorMode): void {
    this.hx.setMode(mode);
  }

  set(theme: Theme): void {
    this.hx.setMode(theme);
  }

  toggle(): void {
    this.set(this.isDark() ? "light" : "dark");
  }
}
