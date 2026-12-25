import type {
  Baseline,
  BaselineComparison,
  CallOffer,
  CallPlan,
  Change,
  ConfirmedCalls,
  Impact,
  SaveCall,
} from "../../core/bindings";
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
  /** Names of the calls of the baseline that were not run. */
  callsNotRun: string[];
}

/** One call in the list the user confirms. */
export interface CallRow {
  /** The request when saving, the index in the file when comparing. */
  key: string;
  name: string;
  tool: string;
  arguments: string;
  /** The server does not mark the tool as read-only, so the call may change something. */
  marked: boolean;
  selected: boolean;
  /** Compare values, not only the structure; chosen when saving. */
  exact: boolean;
  /** Paths to ignore, one per line; typed when saving. */
  ignore: string;
}

type Listed = Pick<CallOffer, "name" | "tool" | "arguments" | "readOnly">;

function callRow(key: string, call: Listed): CallRow {
  return {
    key,
    name: call.name,
    tool: call.tool,
    arguments: JSON.stringify(call.arguments),
    marked: !call.readOnly,
    selected: call.readOnly,
    exact: false,
    ignore: "",
  };
}

export const offerRows = (offers: CallOffer[]): CallRow[] =>
  offers.map((offer) => callRow(offer.requestId, offer));

export const planRows = (plan: CallPlan): CallRow[] =>
  plan.calls.map((call) => callRow(String(call.index), call));

/** The JSON pointers of a text with one per line. A key may hold spaces and commas. */
export function pointers(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line !== "");
}

export function saveCalls(rows: CallRow[]): SaveCall[] {
  return rows
    .filter((row) => row.selected)
    .map((row) => ({ requestId: row.key, exact: row.exact, ignore: pointers(row.ignore) }));
}

export function confirmedCalls(revision: string, rows: CallRow[]): ConfirmedCalls {
  return { revision, indices: rows.filter((row) => row.selected).map((row) => Number(row.key)) };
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
  call: "Call",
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
  if (subject === "call") return {};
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
  if (change.values) {
    const { before, after } = change.values;
    return [
      {
        path: change.path || "response",
        kind: change.kind,
        before: change.kind === "added" ? "" : asText(before),
        after: change.kind === "removed" ? "" : asText(after),
      },
    ];
  }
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
    callsNotRun: result.callsNotRun,
  };
}

export interface BaselineServices {
  ipc: Pick<
    TauriIpcService,
    "baselineCallOffers" | "baselineSave" | "baselineCalls" | "baselineCompare"
  >;
  files: Pick<FileDialogService, "pickSavePath" | "pickOpenPath">;
  toasts: Pick<ToastService, "success" | "fail">;
}

export interface BaselineServerRef {
  id: string;
  name: string;
}

/** What waits for the user to confirm a list of calls. */
export type Pending = { serverId: string; rows: CallRow[] } & (
  | { mode: "save"; ignore: string }
  | { mode: "compare"; path: string; revision: string }
);

export type CompareOutcome = { view: BaselineView } | { error: string };

const failure = (error: unknown): { error: string } => ({
  error: error instanceof IpcError ? error.detail : describeError(error),
});

/** Writes the baseline of a server to a file the user picks; nothing happens on a cancel. */
export async function saveBaseline(
  { ipc, files, toasts }: BaselineServices,
  server: BaselineServerRef,
  chosen: { calls: SaveCall[]; ignore: string[] },
  environmentId: string | null,
): Promise<boolean> {
  try {
    const path = await files.pickSavePath(fileNameFor(server.name, "baseline.json"));
    if (path === null) return false;
    const { failed } = await ipc.baselineSave(
      server.id,
      path,
      chosen.calls,
      chosen.ignore,
      environmentId,
    );
    const note = failed === 0 ? "" : `, ${failed} of its calls failed and are stored as failing`;
    toasts.success(`Saved the baseline of ${server.name}${note}`);
    return true;
  } catch (error) {
    toasts.fail("Could not save the baseline", error);
    return false;
  }
}

/** The list to confirm before saving; without saved requests the baseline is saved at once. */
export async function startSave(
  services: BaselineServices,
  server: BaselineServerRef,
  environmentId: string | null,
): Promise<Pending | null> {
  try {
    const rows = offerRows(await services.ipc.baselineCallOffers(server.id));
    if (rows.length > 0) return { serverId: server.id, mode: "save", rows, ignore: "" };
  } catch (error) {
    services.toasts.fail("Could not save the baseline", error);
    return null;
  }
  await saveBaseline(services, server, { calls: [], ignore: [] }, environmentId);
  return null;
}

/**
 * Compares a server with a file the user picks. A file with calls gives the list to confirm
 * instead; null when the dialog is cancelled.
 */
export async function startCompare(
  { ipc, files }: Pick<BaselineServices, "ipc" | "files">,
  serverId: string,
  environmentId: string | null,
): Promise<Pending | CompareOutcome | null> {
  try {
    const path = await files.pickOpenPath(["json"], BASELINE_DIALOG_TITLE);
    if (path === null) return null;
    const plan = await ipc.baselineCalls(serverId, path);
    if (plan.calls.length > 0) {
      const { revision } = plan;
      return { serverId, mode: "compare", path, revision, rows: planRows(plan) };
    }
    return { view: baselineView(await ipc.baselineCompare(serverId, path, null, environmentId)) };
  } catch (error) {
    return failure(error);
  }
}

/** Compares and runs the calls the user confirmed. */
export async function compareConfirmed(
  { ipc }: Pick<BaselineServices, "ipc">,
  pending: Extract<Pending, { mode: "compare" }>,
  environmentId: string | null,
): Promise<CompareOutcome> {
  try {
    const confirmed = confirmedCalls(pending.revision, pending.rows);
    const result = await ipc.baselineCompare(
      pending.serverId,
      pending.path,
      confirmed,
      environmentId,
    );
    return { view: baselineView(result) };
  } catch (error) {
    return failure(error);
  }
}
