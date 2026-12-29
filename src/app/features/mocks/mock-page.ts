import type { OnInit } from "@angular/core";
import {
  ChangeDetectionStrategy,
  Component,
  computed,
  effect,
  inject,
  input,
  signal,
} from "@angular/core";
import { RouterLink } from "@angular/router";
import { HxCheckbox, HxField, HxSelect } from "@gravionlabs/helix-ui";
import type { MockOptions } from "../../core/bindings";
import { describeError } from "../../core/ipc-error";
import { ToastService } from "../../core/toast.service";
import { WorkspaceTabsService } from "../../ui/tabs/workspace-tabs.service";
import { MockEntries } from "./mock-entries";
import { mockTabId } from "./mocks.model";
import { MocksStore } from "./mocks.store";

/** The page of one mock: what an unmatched request gets, whether answers take their time, and the recorded entries. */
@Component({
  imports: [HxCheckbox, HxField, HxSelect, MockEntries, RouterLink],
  selector: "app-mock-page",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./mock-page.html",
  styleUrl: "./mock-page.css",
})
export class MockPage implements OnInit {
  readonly id = input.required<string>();

  private readonly store = inject(MocksStore);
  private readonly toasts = inject(ToastService);

  protected readonly mock = computed(() => this.store.mocks()?.find((m) => m.id === this.id()));
  protected readonly missing = computed(() => this.store.mocks() !== null && !this.mock());
  protected readonly problem = signal("");
  protected readonly saving = signal(false);
  protected readonly unmatchedOptions: { label: string; value: MockOptions["unmatched"] }[] = [
    { label: "an error", value: "error" },
    { label: "the first response", value: "firstResponse" },
  ];

  constructor() {
    const tabs = inject(WorkspaceTabsService);
    effect(() => {
      const id = this.id();
      const title = `Mock ${this.mock()?.name ?? ""}`.trim();
      tabs.open({ id: mockTabId(id), title, route: `/mocks/${id}` });
    });
  }

  ngOnInit(): void {
    this.store.load().catch((error: unknown) => this.problem.set(describeError(error)));
  }

  protected async changeUnmatched(
    value: unknown,
    select: HxSelect<MockOptions["unmatched"]>,
  ): Promise<void> {
    const unmatched = value === "firstResponse" ? "firstResponse" : "error";
    // Putting the select back reports the stored value, which needs no saving.
    if (unmatched === this.mock()?.options.unmatched) return;
    if (!(await this.save({ unmatched }))) {
      select.value.set(this.mock()?.options.unmatched ?? "error");
    }
  }

  protected async changeLatency(event: Event): Promise<void> {
    const box = event.target as HTMLInputElement;
    if (!(await this.save({ latency: box.checked }))) {
      box.checked = this.mock()?.options.latency ?? false;
    }
  }

  /** Whether the change was stored; the caller puts its control back when it was not. */
  private async save(change: Partial<MockOptions>): Promise<boolean> {
    const mock = this.mock();
    if (!mock) return false;
    this.saving.set(true);
    try {
      await this.store.setOptions(mock.id, { ...mock.options, ...change });
      return true;
    } catch (error) {
      this.toasts.fail("Could not change the mock", error);
      return false;
    } finally {
      this.saving.set(false);
    }
  }
}
