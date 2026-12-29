/** A page of the activity bar. Its route is `/<id>`; routes below it (`/flows/:id/edit`) belong to it. */
export interface ActivityPage {
  readonly id: string;
  readonly label: string;
  /** The icon as the path of a 24×24 line drawing. */
  readonly icon: string;
  readonly position?: "bottom";
}

/** The one view of the sidebar; every route that is no page of the bar belongs to it. */
export const SERVERS_VIEW = {
  id: "servers",
  label: "Servers",
  icon: "M4 4h16v6H4zM4 14h16v6H4zM8 7h.01M8 17h.01",
};

export const ACTIVITY_PAGES: readonly ActivityPage[] = [
  {
    id: "environments",
    label: "Manage environments",
    icon: "M12 3l9 5-9 5-9-5zM3 13l9 5 9-5",
  },
  { id: "history", label: "History", icon: "M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7v5l3 3" },
  { id: "flows", label: "Flows", icon: "M3 4h6v6H3zM15 14h6v6h-6zM9 7h9v7" },
  {
    id: "suites",
    label: "Suites",
    icon: "M9 6h11M9 12h11M9 18h11M3 6l1 1 2-2M3 12l1 1 2-2M3 18h2",
  },
  { id: "compare", label: "Compare", icon: "M7 4L3 8l4 4M3 8h14M17 12l4 4-4 4M21 16H7" },
  {
    id: "mocks",
    label: "Mocks",
    icon: "M4 5h16v10a5 5 0 0 1-5 5H9a5 5 0 0 1-5-5zM9 10h.01M15 10h.01M9 15h6",
  },
  { id: "providers", label: "Providers", icon: "M9 3v5M15 3v5M6 8h12v4a6 6 0 0 1-12 0zM12 18v3" },
  { id: "traces", label: "Traces", icon: "M3 6h9M7 12h11M12 18h9" },
  { id: "prices", label: "Prices", icon: "M12 3v18M17 7H10a3 3 0 0 0 0 6h4a3 3 0 0 1 0 6H6" },
  { id: "clients", label: "Clients", icon: "M3 5h18v11H3zM8 20h8M12 16v4" },
  {
    id: "settings",
    label: "Settings",
    icon: "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4",
    position: "bottom",
  },
];
