import type { MockHandshake } from "../../core/bindings";

/** `initialize (protocol 2025-06-18, client x 1.0)`, or the method alone. */
export function describeHandshake({ method, protocolVersion, client }: MockHandshake): string {
  const details = [
    protocolVersion === null ? "" : `protocol ${protocolVersion}`,
    client === null ? "" : `client ${client}`,
  ].filter(Boolean);
  return details.length === 0 ? method : `${method} (${details.join(", ")})`;
}

/** The workspace tab of the page of one mock. */
export function mockTabId(id: string): string {
  return `mock:${id}`;
}
