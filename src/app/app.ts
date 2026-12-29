import { Component, inject } from "@angular/core";
import { RouterOutlet } from "@angular/router";
import { HxCommandPalette } from "@gravionlabs/helix-app";
import { HxAppShell } from "@gravionlabs/helix-app/workbench";
import { HxConfirmDialog, HxToast } from "@gravionlabs/helix-ui";
import { ActivityBar } from "./ui/activity-bar/activity-bar";
import { INSPECTOR_LIMITS, PaneLayoutService, SIDEBAR_LIMITS } from "./ui/pane-layout.service";
import { ClientRequests } from "./features/client-requests/client-requests";
import { StudioCommands } from "./features/commands/studio-commands.service";
import { FlowConfirmations } from "./features/flows/flow-confirmations";
import { StatusBar } from "./ui/status-bar/status-bar";
import { Tabs } from "./ui/tabs/tabs";
import { WorkspaceTabsService } from "./ui/tabs/workspace-tabs.service";
import { Toolbar } from "./ui/toolbar/toolbar";
import { Sidebar } from "./features/sidebar/sidebar";
import { InspectorPanel } from "./features/inspector/inspector-panel";

@Component({
  selector: "app-root",
  imports: [
    RouterOutlet,
    ActivityBar,
    HxAppShell,
    HxCommandPalette,
    HxConfirmDialog,
    HxToast,
    ClientRequests,
    FlowConfirmations,
    StatusBar,
    Tabs,
    Toolbar,
    Sidebar,
    InspectorPanel,
  ],
  templateUrl: "./app.html",
  styleUrl: "./app.css",
})
export class App {
  protected readonly layout = inject(PaneLayoutService);
  protected readonly sidebarLimits = SIDEBAR_LIMITS;
  protected readonly inspectorLimits = INSPECTOR_LIMITS;
  protected readonly tabs = inject(WorkspaceTabsService);

  constructor() {
    // Registers the commands of the palette and their shortcuts.
    inject(StudioCommands);
  }
}
