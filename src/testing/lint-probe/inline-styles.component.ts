import { ChangeDetectionStrategy, Component } from "@angular/core";

/** Lint probe (#549): inline styles outside a spec file fail `mcp-studio/no-inline-styles`. */
@Component({
  selector: "app-inline-styles-probe",
  changeDetection: ChangeDetectionStrategy.OnPush,
  templateUrl: "./helix-probe.component.html",
  styles: `
    :host {
      display: block;
    }
  `,
})
export class InlineStylesProbe {}
