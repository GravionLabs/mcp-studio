/** Whether a modal dialog is open in the document; no app shortcut runs then. */
export function hasModalDialog(root: ParentNode): boolean {
  return root.querySelector('[aria-modal="true"]') !== null;
}
