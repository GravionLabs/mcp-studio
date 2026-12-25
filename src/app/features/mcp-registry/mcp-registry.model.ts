import type { McpRegistryPackage, McpRegistryServer } from "../../core/bindings";

/** Characters the registry is searched for at least. */
export const MIN_SEARCH = 3;

/** Whether a search text is too short to be sent. No text at all lists every server. */
export function tooShort(term: string): boolean {
  const length = Array.from(term).length;
  return length > 0 && length < MIN_SEARCH;
}

/** Only such a link is opened; the core checks it again. */
export function isHttps(link: string): boolean {
  try {
    return new URL(link).protocol === "https:";
  } catch {
    return false;
  }
}

/** A page added to the list; a server that is listed already is not added again. */
export function appendServers(
  listed: readonly McpRegistryServer[],
  page: readonly McpRegistryServer[],
): McpRegistryServer[] {
  const names = new Set(listed.map((server) => server.name));
  const added = page.filter((server) => !names.has(server.name) && names.add(server.name));
  return [...listed, ...added];
}

/** One package as a line: its kind, what to install, the version and the transport. */
export function describePackage(pack: McpRegistryPackage): string {
  return [pack.registryType, pack.identifier, pack.version, pack.transport]
    .filter(Boolean)
    .join(" · ");
}
