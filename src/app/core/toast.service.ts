import { computed, inject, Injectable } from "@angular/core";
import { HxMessageService, type HxToastMessage } from "@gravionlabs/helix-ui";

export type ToastKind = "info" | "success" | "error";

export interface Toast {
  id: number;
  kind: ToastKind;
  message: string;
  /** Extra technical detail, shown below the message. */
  detail?: string;
}

const LIFETIME_MS: Record<ToastKind, number> = { info: 4000, success: 3000, error: 10000 };

function toToast({ id, severity, summary, detail }: HxToastMessage): Toast {
  return { id, kind: severity as ToastKind, message: summary ?? "", detail };
}

/**
 * Transient notifications, shown by the `<hx-toast>` of the app root. Errors linger longer and can
 * carry details. The only code that knows `HxMessageService`.
 */
@Injectable({ providedIn: "root" })
export class ToastService {
  private readonly messages = inject(HxMessageService);
  readonly toasts = computed(() => this.messages.messages().map(toToast));

  info(message: string): number {
    return this.push("info", message);
  }

  success(message: string): number {
    return this.push("success", message);
  }

  error(message: string, detail?: string): number {
    return this.push("error", message, detail);
  }

  /** Reports an unknown thrown value as an error toast. */
  fail(context: string, error: unknown): number {
    const detail = error instanceof Error ? error.message : String(error);
    return this.error(context, detail);
  }

  dismiss(id: number): void {
    this.messages.remove(id);
  }

  /** `<hx-toast>` removes the message after `life`, and waits while it is hovered or focused. */
  private push(kind: ToastKind, summary: string, detail?: string): number {
    return this.messages.add({ severity: kind, summary, detail, life: LIFETIME_MS[kind] });
  }
}
