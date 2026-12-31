Extends: node_modules/@gravionlabs/helix-ui/styleguide/STYLEGUIDE.md

# UI style guide of MCP Studio

The guide of Helix holds. These rules are of this app only.

- Every component keeps its template in a `.html` file and its styles in a `.css` file next to it.
- App CSS uses `var(--h-*)` tokens and `var(--json-max-height)`, the height a parent gives to `app-json-view`; no
  other custom property.
- JSON that is only read is shown with `app-json-view`.
- A tool call that a generated or automated flow wants to make asks the user first.
- A secret is shown as its `keyring:` reference or masked, never as its value.

## How it is checked

- `pnpm lint` runs the rules of `helix-lint`, among them: app CSS does not set a color of a control. An exception is
  a `helixAllow` entry with a reason in `stylelint.config.mjs` or `eslint.config.mjs`.
- `pnpm test:e2e` builds the demo and runs axe-core (WCAG 2.2 A and AA) and the
  [contrast check of Helix](https://github.com/GravionLabs/helix/blob/main/docs/LINT.md#contrast-of-controls) over
  the views of `e2e/views.ts` in the light and the dark theme. Install the browser once with
  `pnpm exec playwright install chromium`. A finding that stays is an entry of `e2e/baseline.json` with a reason; an
  entry that no longer matches anything fails the check.
- A new page, dialog or menu that looks unlike the existing ones gets a view in `e2e/views.ts`.
