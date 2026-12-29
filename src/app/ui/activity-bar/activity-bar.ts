import {
  Component,
  computed,
  inject,
  input,
  output,
  type TemplateRef,
  viewChildren,
} from "@angular/core";
import { Router } from "@angular/router";
import { HxActivityBar, type HxActivityBarItem } from "@gravionlabs/helix-app/workbench";
import { ACTIVITY_PAGES, type ActivityPage, SERVERS_VIEW } from "./activity-bar.items";

/** The rail at the left edge: the Servers view of the sidebar and the pages of the app. */
@Component({
  selector: "app-activity-bar",
  imports: [HxActivityBar],
  templateUrl: "./activity-bar.html",
  styleUrl: "./activity-bar.css",
})
export class ActivityBar {
  readonly sidebarOpen = input.required<boolean>();
  /** The Servers item was chosen: show or hide the sidebar. */
  readonly serversSelected = output<void>();

  private readonly router = inject(Router);
  private readonly icons = viewChildren<TemplateRef<unknown>>("icon");

  protected readonly entries: readonly ActivityPage[] = [SERVERS_VIEW, ...ACTIVITY_PAGES];
  protected readonly items = computed<HxActivityBarItem[]>(() => {
    const icons = this.icons();
    return this.entries.map((entry, index) => ({
      ...entry,
      position: entry.position ?? "top",
      icon: icons[index],
    }));
  });

  /** The page of the current route, else the Servers view. */
  protected readonly activeId = computed(() => {
    const url = this.router.lastSuccessfulNavigation()?.finalUrl?.toString() ?? this.router.url;
    const segment = url.split(/[/?#;(]/)[1];
    return ACTIVITY_PAGES.find((page) => page.id === segment)?.id ?? SERVERS_VIEW.id;
  });

  /** A page is marked whether or not the sidebar is open; Servers only while it is. */
  protected readonly marked = computed(
    () => this.activeId() !== SERVERS_VIEW.id || this.sidebarOpen(),
  );

  protected select(id: string): void {
    if (id === SERVERS_VIEW.id) this.serversSelected.emit();
    else void this.router.navigateByUrl(`/${id}`);
  }
}
