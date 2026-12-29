import { ChangeDetectionStrategy, Component, computed, inject } from "@angular/core";
import { Router } from "@angular/router";
import { HxTabBar } from "@gravionlabs/helix-ui";
import { WorkspaceTabsService } from "./workspace-tabs.service";

/** The open pages, drawn by `hx-tab-bar`: arrow keys, Home and End select, Delete and Ctrl+W close. */
@Component({
  selector: "app-tabs",
  imports: [HxTabBar],
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./tabs.html",
  host: { "(document:click)": "reopenFromList($event)" },
})
export class Tabs {
  protected readonly tabs = inject(WorkspaceTabsService);
  private readonly router = inject(Router);

  protected readonly items = computed(() =>
    this.tabs.tabs().map(({ id, title }) => ({ id, label: title })),
  );

  protected select(id: string | null): void {
    if (id === null) return;
    this.tabs.activate(id);
    this.showActive();
  }

  /**
   * The bar reports a change of the active tab only. Choosing the active one (click, Enter, Space)
   * still returns to its page, e.g. from the welcome page.
   */
  protected reopen(event: Event): void {
    if ((event.target as Element).closest('[role="tab"]')) this.showActive();
  }

  /**
   * The same for the list of all tabs. Its entries are in an overlay outside the bar, so only the
   * document sees their clicks; Enter and Space click them too.
   */
  protected reopenFromList(event: Event): void {
    const list = '[role="menu"][aria-label="All tabs"] [role^="menuitem"]';
    if ((event.target as Element).closest(list)) this.showActive();
  }

  protected close(id: string): void {
    this.tabs.close(id);
    void this.router.navigateByUrl(this.tabs.active()?.route ?? "/");
  }

  private showActive(): void {
    const active = this.tabs.active();
    if (active) void this.router.navigateByUrl(active.route);
  }
}
