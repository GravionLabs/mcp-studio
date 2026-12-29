import { Injectable, inject } from "@angular/core";
import { HxConfirmationService, HxDialogService } from "@gravionlabs/helix-ui";
import { firstValueFrom } from "rxjs";
import { PromptDialog, type PromptDialogData } from "../ui/dialog/prompt-dialog";

/**
 * In-app confirm and prompt dialogs, a thin adapter over the Helix dialogs: native `window.confirm` /
 * `window.prompt` are unreliable in desktop webviews. Questions are asked one after the other. A confirm needs the
 * `<hx-confirm-dialog />` of the root component.
 */
@Injectable({ providedIn: "root" })
export class DialogService {
  private readonly confirmations = inject(HxConfirmationService);
  private readonly dialogs = inject(HxDialogService);
  /** Settles when the question asked last is answered. */
  private last: Promise<unknown> = Promise.resolve();

  confirm(
    message: string,
    options: { confirmLabel?: string; danger?: boolean } = {},
  ): Promise<boolean> {
    return this.inTurn(() =>
      this.confirmations.confirmAsync({
        message,
        acceptLabel: options.confirmLabel ?? "OK",
        rejectLabel: "Cancel",
        acceptSeverity: options.danger ? "danger" : "primary",
      }),
    );
  }

  /**
   * Resolves to the trimmed text, or null when cancelled or left empty. With `allowEmpty`, a
   * confirmed empty text resolves to "" and only cancelling gives null.
   */
  prompt(
    message: string,
    initial = "",
    confirmLabel = "OK",
    allowEmpty = false,
  ): Promise<string | null> {
    return this.inTurn(async () => {
      const ref = this.dialogs.open<PromptDialog, string, PromptDialogData>(PromptDialog, {
        data: { message, initial, confirmLabel },
        ariaLabel: message,
        width: "28rem",
      });
      const text = (await firstValueFrom(ref.closed))?.trim() ?? null;
      return text === "" && !allowEmpty ? null : text;
    });
  }

  /** Asks once every earlier question is answered, so that only one is open at a time. */
  private inTurn<T>(ask: () => Promise<T>): Promise<T> {
    const answer = this.last.then(ask);
    // A question that could not be asked must not hold up the next one; its caller gets the error.
    this.last = answer.catch(() => undefined);
    return answer;
  }
}
