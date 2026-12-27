import type { ResourceInfo, ToolInfo } from "../../core/bindings";
import type { JsonSchema } from "../playground/schema-form.model";
import { kindOf, resolve } from "../playground/schema-form.model";

export interface ParameterRow {
  name: string;
  type: string;
  required: boolean;
  description: string;
}

/** The first protocol version without `initialize` and sessions. */
const FIRST_STATELESS_VERSION = "2026-07-28";

/**
 * The protocol version with how a connection of that version starts: `server/discover` and no
 * session, or `initialize` and a session. A string that is not a version date stays as it is.
 */
export function protocolLabel(version: string): string {
  if (!/^\d{4}-\d{2}-\d{2}$/.test(version)) return version;
  return `${version} · ${version >= FIRST_STATELESS_VERSION ? "stateless" : "session"}`;
}

/**
 * {@link protocolLabel} of the negotiated version, with the version chosen for the server when the
 * server answered with another one.
 */
export function protocolSummary(negotiated: string, requested: string | null): string {
  const label = protocolLabel(negotiated);
  return requested && requested !== negotiated ? `${label} (chosen: ${requested})` : label;
}

/** Flattens a tool's `inputSchema` into a table of top-level parameters. */
export function describeParameters(schema: unknown): ParameterRow[] {
  if (typeof schema !== "object" || schema === null) return [];
  const root = schema as JsonSchema;
  const resolved = resolve(root, root);
  const required = new Set(resolved.required ?? []);
  return Object.entries(resolved.properties ?? {}).map(([name, property]) => {
    const p = resolve(property, root);
    const kind = kindOf(property, root);
    let type: string = kind;
    if (kind === "enum") type = `enum (${(p.enum ?? []).map((v) => JSON.stringify(v)).join(", ")})`;
    else if (kind === "array") type = `array of ${p.items ? kindOf(p.items, root) : "any"}`;
    else if (kind === "json") type = "json";
    return { name, type, required: required.has(name), description: p.description ?? "" };
  });
}

/** Case-insensitive filter over the given text fields. */
export function matches(query: string, ...fields: (string | null | undefined)[]): boolean {
  const q = query.trim().toLowerCase();
  return q === "" || fields.some((f) => f?.toLowerCase().includes(q));
}

/**
 * The variables of a resource template that only uses plain `{name}` expressions, in order of first
 * appearance. `null` when it has none or uses operators (`{+path}`, `{?query}`, `{list*}`) that the
 * per-variable form cannot fill in; those are edited as text.
 */
export function templateVariables(template: string): string[] | null {
  const names: string[] = [];
  for (const match of template.matchAll(/\{([^}]*)\}/g)) {
    const name = match[1] ?? "";
    if (!/^[A-Za-z0-9_.]+$/.test(name)) return null;
    if (!names.includes(name)) names.push(name);
  }
  return names.length > 0 ? names : null;
}

/** The URI of a template with its variables filled in (percent-encoded). */
export function fillTemplate(template: string, values: Record<string, string>): string {
  return template.replace(/\{([^}]*)\}/g, (_, name: string) =>
    encodeURIComponent(values[name] ?? ""),
  );
}

/** The `ui://` address a tool names; `null` when it names none or one that is not a UI address. */
export function uiAddress(tool: ToolInfo): string | null {
  return tool.ui && !tool.ui.problem ? tool.ui.resourceUri : null;
}

export interface ResourceEntry {
  uri: string;
  /** `null` when only tools name the resource. */
  listed: ResourceInfo | null;
  /** Names of the tools that use the resource as their UI. */
  tools: string[];
}

/** The listed resources, then the `ui://` resources that only tools name, each of those once. */
export function resourceEntries(resources: ResourceInfo[], tools: ToolInfo[]): ResourceEntry[] {
  const users = new Map<string, string[]>();
  for (const tool of tools) {
    const uri = uiAddress(tool);
    if (uri !== null) users.set(uri, [...(users.get(uri) ?? []), tool.name]);
  }
  const listed = new Set(resources.map((r) => r.uri));
  return [
    ...resources.map((r) => ({ uri: r.uri, listed: r, tools: users.get(r.uri) ?? [] })),
    ...[...users]
      .filter(([uri]) => !listed.has(uri))
      .map(([uri, names]) => ({ uri, listed: null, tools: names })),
  ];
}
