import type { Baseline, BaselineComparison, Change, Impact } from "../../core/bindings";
import { type FileDialogService, fileNameFor } from "../../core/file-dialog.service";
import { IpcError, describeError } from "../../core/ipc-error";
import type { TauriIpcService } from "../../core/tauri-ipc.service";
import type { ToastService } from "../../core/toast.service";
import { diffJson } from "../../ui/json-diff/json-diff";
import { formatTokens } from "../inspector/inspector.model";
import { type DefinitionRow, asText } from "./server-detail.model";

export const BASELINE_DIALOG_TITLE = "Compare with baseline";

/** One change with the differences of its definition that belong to it. */
export interface BaselineChange {
  /** What changed, for example `Tool get_forecast`. */
  target: string;
  path: string;
  message: string;
  rows: DefinitionRow[];
}

export interface ChangeGroup {
  impact: Impact;
  icon: string;
  title: string;
  changes: BaselineChange[];
}

export interface TokenRow {
  name: string;
  before: string;
  after: string;
  /** With plus or minus; `±0` when nothing changed. */
  delta: string;
}

export interface BaselineView {
  /** The classes that have changes, breaking first. */
  groups: ChangeGroup[];
  tools: TokenRow[];
  server: TokenRow;
}

const CLASSES: readonly Omit<ChangeGroup, "changes">[] = [
  { impact: "breaking", icon: "✖", title: "Breaking changes" },
  { impact: "unknown", icon: "?", title: "Unknown changes, please check" },
  { impact: "compatible", icon: "✓", title: "Compatible changes" },
];

const SUBJECTS: Record<Change["subject"], string> = {
  server: "Server",
  tool: "Tool",
  resource: "Resource",
  resourceTemplate: "Resource template",
  prompt: "Prompt",
};

/** A definition without its empty fields, the arguments of a prompt by name as the paths say. */
function comparable(definition: object): Record<string, unknown> {
  const entries = Object.entries(definition)
    .filter(([, value]) => value !== null && value !== undefined)
    .map(([key, value]): [string, unknown] =>
      key === "arguments" && Array.isArray(value)
        ? [key, Object.fromEntries(value.map((a: { name: string }) => [a.name, comparable(a)]))]
        : [key, value],
    );
  return Object.fromEntries(entries);
}

function definitionOf(side: Baseline, { subject, name }: Change): Record<string, unknown> {
  if (subject === "server") {
    return { ...side.server, protocolVersion: side.protocolVersion };
  }
  const found: object[] = {
    tool: () => side.tools.filter((t) => t.name === name),
    resource: () => side.resources.filter((r) => r.uri === name),
    resourceTemplate: () => side.resourceTemplates.filter((t) => t.uriTemplate === name),
    prompt: () => side.prompts.filter((p) => p.name === name),
  }[subject]();
  // A name the server lists more than once is compared as a whole.
  if (found.length > 1) return { listed: found.map(comparable) };
  return found[0] ? comparable(found[0]) : {};
}

/** The pointer of `diffJson` in the form of the path of a change. */
function dotted(pointer: string): string {
  return pointer
    .slice(1)
    .split("/")
    .map((key) => key.replace(/~1/g, "/").replace(/~0/g, "~"))
    .join(".");
}

/** The differences at, below or above the path of a change; all of them for the whole definition. */
function rowsOf(result: BaselineComparison, change: Change): DefinitionRow[] {
  const entries = diffJson(definitionOf(result.before, change), definitionOf(result.after, change));
  const { path } = change;
  return entries
    .filter((entry) => {
      const at = dotted(entry.path);
      return path === "" || at === path || at.startsWith(`${path}.`) || path.startsWith(`${at}.`);
    })
    .map((entry) => ({
      path: entry.path,
      kind: entry.kind,
      before: asText(entry.before),
      after: asText(entry.after),
    }));
}

function signed(difference: number): string {
  if (difference === 0) return "±0";
  return difference > 0 ? `+${difference}` : `−${-difference}`;
}

export function baselineView(result: BaselineComparison): BaselineView {
  const { comparison } = result;
  const row = (name: string, before: number | null, after: number | null): TokenRow => {
    const count = (tokens: number | null) =>
      tokens === null ? "—" : formatTokens(tokens, comparison.tokenSource);
    return {
      name,
      before: count(before),
      after: count(after),
      delta: signed((after ?? 0) - (before ?? 0)),
    };
  };
  return {
    groups: CLASSES.map((group) => ({
      ...group,
      changes: comparison.changes
        .filter((change) => change.impact === group.impact)
        .map((change) => ({
          target: `${SUBJECTS[change.subject]} ${change.name}`,
          path: change.path,
          message: change.message,
          rows: rowsOf(result, change),
        })),
    })).filter((group) => group.changes.length > 0),
    tools: comparison.tools.map((t) => row(t.name, t.before, t.after)),
    server: row("All tools", comparison.tokensBefore, comparison.tokensAfter),
  };
}

export interface BaselineServices {
  ipc: Pick<TauriIpcService, "baselineSave" | "baselineCompare">;
  files: Pick<FileDialogService, "pickSavePath" | "pickOpenPath">;
  toasts: Pick<ToastService, "success" | "fail">;
}

/** Writes the baseline of a server to a file the user picks; nothing happens on a cancel. */
export async function saveBaseline(
  { ipc, files, toasts }: BaselineServices,
  server: { id: string; name: string },
): Promise<void> {
  try {
    const path = await files.pickSavePath(fileNameFor(server.name, "baseline.json"));
    if (path === null) return;
    await ipc.baselineSave(server.id, path);
    toasts.success(`Saved the baseline of ${server.name}`);
  } catch (error) {
    toasts.fail("Could not save the baseline", error);
  }
}

export type CompareOutcome = { view: BaselineView } | { error: string };

/** Compares a server with a file the user picks; null when the dialog is cancelled. */
export async function compareBaseline(
  { ipc, files }: Pick<BaselineServices, "ipc" | "files">,
  serverId: string,
): Promise<CompareOutcome | null> {
  try {
    const path = await files.pickOpenPath(["json"], BASELINE_DIALOG_TITLE);
    if (path === null) return null;
    return { view: baselineView(await ipc.baselineCompare(serverId, path)) };
  } catch (error) {
    return { error: error instanceof IpcError ? error.detail : describeError(error) };
  }
}
