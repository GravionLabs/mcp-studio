/** Whether a modal dialog is open in the document; no app shortcut runs then. */
export function hasModalDialog(root: ParentNode): boolean {
  return root.querySelector('[aria-modal="true"]') !== null;
}

/** Widgets that use a typed letter themselves, such as `hx-select` to find an option. */
const TAKES_LETTERS = '[role="combobox"], [role="listbox"], [role="menu"]';

/**
 * Whether an app shortcut may run for the key: not while a modal dialog is open, and a key without
 * Ctrl, Alt or Cmd not inside a combobox, list box or menu.
 */
export function allowsShortcut(event: KeyboardEvent, root: ParentNode): boolean {
  if (hasModalDialog(root)) return false;
  if (event.ctrlKey || event.altKey || event.metaKey) return true;
  return !(event.target as Element | null)?.closest?.(TAKES_LETTERS);
}
