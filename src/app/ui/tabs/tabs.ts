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
   * The bar reports a change of the active tab only. Choosing the active one (click, Enter, Space or
   * in the list of all tabs) still returns to its page, e.g. from the welcome page.
   */
  protected reopen(event: Event): void {
    const target = event.target as Element;
    if (target.closest('[role="tab"], [role^="menuitem"]')) this.showActive();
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
