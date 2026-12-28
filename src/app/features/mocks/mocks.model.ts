import type { MockEntry, MockHandshake, MockPayloads } from "../../core/bindings";

/** `initialize (protocol 2025-06-18, client x 1.0)`, or the method alone. */
export function describeHandshake({ method, protocolVersion, client }: MockHandshake): string {
  const details = [
    protocolVersion === null ? "" : `protocol ${protocolVersion}`,
    client === null ? "" : `client ${client}`,
  ].filter(Boolean);
  return details.length === 0 ? method : `${method} (${details.join(", ")})`;
}

/** `tools/call add`, or the method alone when it names no tool, resource or prompt. */
export function describeEntry({ method, name }: MockEntry): string {
  return name === null ? method : `${method} ${name}`;
}

/** Whether the user changed one of the texts of an entry. */
export function isChanged(stored: MockPayloads, draft: MockPayloads): boolean {
  return stored.params !== draft.params || stored.response !== draft.response;
}

/** The workspace tab of the page of one mock. */
export function mockTabId(id: string): string {
  return `mock:${id}`;
}
