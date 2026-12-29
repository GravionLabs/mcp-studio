import { Injectable } from "@angular/core";
import type { ServerFormState } from "./server-form.model";

/** Hands a filled form to the page **New server**, which reads it once: the next one is empty. */
@Injectable({ providedIn: "root" })
export class ServerDraft {
  private form: ServerFormState | null = null;

  offer(form: ServerFormState): void {
    this.form = form;
  }

  take(): ServerFormState | null {
    const form = this.form;
    this.form = null;
    return form;
  }
}
