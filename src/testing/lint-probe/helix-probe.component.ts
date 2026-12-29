import { Component } from "@angular/core";

/** Lint probe (#520): the helix ratchet hands the text of `styles` to Stylelint. */
@Component({
  selector: "app-helix-probe",
  templateUrl: "./helix-probe.component.html",
  styles: `
    :host {
      color: var(--text);
    }
  `,
})
export class HelixProbeComponent {}
