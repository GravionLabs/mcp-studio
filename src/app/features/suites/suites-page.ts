import type { OnInit } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  DestroyRef,
  computed,
  effect,
  inject,
  input,
  signal,
  untracked,
} from "@angular/core";
import { Router } from "@angular/router";
import {
  HxAutoComplete,
  HxButton,
  HxField,
  HxInput,
  HxList,
  HxListRow,
  HxSelect,
} from "@gravionlabs/helix-ui";
import type { TestSuite } from "../../core/bindings";
import { DialogService } from "../../core/dialog.service";
import { FileDialogService } from "../../core/file-dialog.service";
import { TauriIpcService } from "../../core/tauri-ipc.service";
import { ToastService } from "../../core/toast.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { ExplorerStore } from "../explorer/explorer.store";
import { ServersStore } from "../servers/servers.store";
import type { CaseDraft, ExpectationKind, SuiteDraft } from "./suites.model";
import {
  describeExpectation,
  draftOf,
  exportSuite,
  importSuite,
  isUnsaved,
  matchingTools,
  newCase,
  newSuite,
  problems,
  toInput,
} from "./suites.model";

/** Test suites of a server: inputs with the tool or answer a model should give. */
@Component({
  selector: "app-suites-page",
  changeDetection: ChangeDetectionStrategy.OnPush,
  imports: [HxAutoComplete, HxButton, HxField, HxInput, HxList, HxListRow, HxSelect],
  templateUrl: "./suites-page.html",
  styleUrl: "./suites-page.css",
})
export class SuitesPage implements OnInit {
  /** `?server=<id>&suite=<id>` chooses the server and puts the suite in the editor. */
  readonly server = input<string>();
  readonly suite = input<string>();

  private readonly router = inject(Router);
  private readonly destroyRef = inject(DestroyRef);
  private readonly ipc = inject(TauriIpcService);
  private readonly toasts = inject(ToastService);
  private readonly dialogs = inject(DialogService);
  private readonly files = inject(FileDialogService);
  private readonly tabs = inject(WorkspaceTabsService);
  private readonly explorer = inject(ExplorerStore);
  protected readonly servers = inject(ServersStore);

  protected readonly serverId = signal<string | null>(null);
  protected readonly suites = signal<TestSuite[]>([]);
  protected readonly draft = signal<SuiteDraft | null>(null);
  protected readonly toolNames = computed(() => {
    const id = this.serverId();
    return id ? this.explorer.snapshot(id).tools.map((t) => t.name) : [];
  });
  /** What was typed into the tool field that has the focus; empty offers every tool. */
  protected readonly toolQuery = signal("");
  protected readonly suggestions = computed(() =>
    matchingTools(this.toolNames(), this.toolQuery()),
  );
  protected readonly issues = computed(() => {
    const draft = this.draft();
    return draft ? problems(draft) : [];
  });
  protected readonly unsaved = computed(() => {
    const id = this.serverId();
    const draft = this.draft();
    return id !== null && draft !== null && isUnsaved(id, draft, this.suites());
  });
  protected readonly kinds: { value: ExpectationKind; label: string }[] = [
    { value: "tool", label: "calls the tool" },
    { value: "noTool", label: "calls no tool" },
    { value: "answer", label: "answers with" },
  ];
  protected describe = describeExpectation;

  constructor() {
    this.tabs.open({ id: "suites", title: "Test suites", route: "/suites" });
    effect(() => {
      const first = this.servers.servers()[0];
      // A link wins over the first server.
      if ((this.server() && this.suite()) || this.serverId() !== null || !first) return;
      untracked(() => void this.chooseServer(first.id));
    });
    effect(() => {
      const server = this.server();
      const suite = this.suite();
      if (server && suite) untracked(() => void this.openLink(server, suite));
    });
  }

  ngOnInit(): void {
    this.draft.set(null);
  }

  private async openLink(serverId: string, suiteId: string): Promise<void> {
    this.serverId.set(serverId);
    this.draft.set(null);
    // The list of the server shown before must not answer for this one.
    this.suites.set([]);
    const read = await this.refresh();
    // Left the page, or another link came first.
    if (this.destroyRef.destroyed || this.server() !== serverId || this.suite() !== suiteId) return;
    // The user may have chosen another server while the list was read.
    if (this.serverId() === serverId) {
      const found = this.suites().find((suite) => suite.id === suiteId);
      if (found) this.draft.set(draftOf(found));
      else if (read) {
        this.toasts.error("This test suite does not exist");
        // The server of a dead link may be gone too; then the first one is chosen.
        const known = this.servers.servers().some((server) => server.id === serverId);
        if (!known) this.serverId.set(null);
      }
    }
    // Without this, the same link again would be the same address and do nothing.
    await this.router.navigate([], {
      queryParams: { server: null, suite: null },
      queryParamsHandling: "merge",
      replaceUrl: true,
    });
  }

  protected async chooseServer(id: string): Promise<void> {
    this.serverId.set(id);
    this.draft.set(null);
    this.suites.set([]);
    await this.refresh();
  }

  /** Whether the suites could be read. An answer for a server no longer chosen is ignored. */
  protected async refresh(): Promise<boolean> {
    const id = this.serverId();
    if (id === null) return false;
    try {
      const suites = await this.ipc.testSuiteList(id);
      if (this.serverId() === id) this.suites.set(suites);
      return true;
    } catch (error) {
      this.toasts.fail("Could not load the suites", error);
      return false;
    }
  }

  protected text(event: Event): string {
    return (event.target as HTMLInputElement | HTMLTextAreaElement).value;
  }

  protected create(): void {
    this.draft.set(newSuite());
  }

  protected edit(suite: TestSuite): void {
    this.draft.set(draftOf(suite));
  }

  protected patch(patch: Partial<SuiteDraft>): void {
    this.draft.update((d) => (d ? { ...d, ...patch } : d));
  }

  protected patchCase(key: number, patch: Partial<CaseDraft>): void {
    this.draft.update((d) =>
      d ? { ...d, cases: d.cases.map((c) => (c.key === key ? { ...c, ...patch } : c)) } : d,
    );
  }

  protected addCase(): void {
    this.draft.update((d) => (d ? { ...d, cases: [...d.cases, newCase()] } : d));
  }

  protected removeCase(key: number): void {
    this.draft.update((d) => (d ? { ...d, cases: d.cases.filter((c) => c.key !== key) } : d));
  }

  protected async save(): Promise<void> {
    const draft = this.draft();
    const serverId = this.serverId();
    if (!draft || serverId === null || this.issues().length > 0) return;
    try {
      const saved = await this.ipc.testSuiteSave(draft.id, toInput(serverId, draft));
      this.draft.set(draftOf(saved));
      await this.refresh();
      this.toasts.success(`Saved ${saved.name}`);
    } catch (error) {
      this.toasts.fail("Could not save the suite", error);
    }
  }

  protected exportFile(suite: { id: string; name: string }): Promise<void> {
    return exportSuite({ ipc: this.ipc, files: this.files, toasts: this.toasts }, suite);
  }

  /** Imports a suite and shows it, with its server, which may not be the chosen one. */
  protected async importFile(): Promise<void> {
    const imported = await importSuite({ ipc: this.ipc, files: this.files, toasts: this.toasts });
    if (!imported) return;
    await this.chooseServer(imported.serverId);
    this.draft.set(draftOf(imported));
  }

  protected async remove(suite: { id: string; name: string }): Promise<void> {
    const confirmed = await this.dialogs.confirm(`Delete the suite ${suite.name}?`, {
      confirmLabel: "Delete",
      danger: true,
    });
    if (!confirmed) return;
    try {
      await this.ipc.testSuiteDelete(suite.id);
      if (this.draft()?.id === suite.id) this.draft.set(null);
      await this.refresh();
    } catch (error) {
      this.toasts.fail("Could not delete the suite", error);
    }
  }
}
