import { Service, effect, inject } from "@angular/core";
import { Router } from "@angular/router";
import { HxCommandRegistry, HxPaletteRegistry, HxShortcutRegistry } from "@gravionlabs/helix-app";
import { KEY_VALUE_STORE } from "../../core/storage";
import { ThemeService } from "../../core/theme.service";
import { PaneLayoutService } from "../../ui/pane-layout.service";
import {
  fixedCommands,
  readRecent,
  readShortcuts,
  writeRecent,
  writeShortcuts,
} from "./commands.model";

/** Registers the commands of the app with Helix; keeps what the palette ran last and the chosen keys. */
@Service()
export class StudioCommands {
  private readonly router = inject(Router);
  private readonly theme = inject(ThemeService);
  private readonly layout = inject(PaneLayoutService);
  private readonly palette = inject(HxPaletteRegistry);
  private readonly registry = inject(HxCommandRegistry);
  private readonly shortcuts = inject(HxShortcutRegistry);
  private readonly store = inject(KEY_VALUE_STORE);

  readonly fixed = fixedCommands({
    navigate: (url) => this.router.navigateByUrl(url),
    toggleTheme: () => this.theme.toggle(),
    toggleInspector: () => this.layout.toggleInspector(),
    palette: this.palette,
  });

  constructor() {
    for (const command of this.fixed) this.registry.register(command);
    this.palette.recent.set(readRecent(this.store));
    effect(() => writeRecent(this.store, this.palette.recent()));
    this.shortcuts.overrides.set(readShortcuts(this.store));
    effect(() => writeShortcuts(this.store, this.shortcuts.overrides()));
  }
}
