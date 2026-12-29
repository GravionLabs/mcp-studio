// The updater is configured in files no compiler checks against each other. A mistake there shows
// only in an installed build, which then cannot update itself any more.

import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (path: string) => readFileSync(path, "utf8");
const json = (path: string) => JSON.parse(read(path));

describe("updater setup", () => {
  it("takes the crate from the tag of the version of the npm packages", () => {
    const { dependencies, devDependencies } = json("package.json");
    const helix = Object.entries<string>({ ...dependencies, ...devDependencies }).filter(([name]) =>
      name.startsWith("@gravionlabs/helix-"),
    );
    const tag = /^tauri-plugin-helix = \{.*\btag = "v([^"]+)"/m.exec(read("src-tauri/Cargo.toml"));

    expect(helix.map(([name]) => name)).toContain("@gravionlabs/helix-tauri");
    expect(helix.filter(([, version]) => version !== tag?.[1])).toEqual([]);
  });

  it("leaves tauri-plugin-updater to the crate, as registering it twice fails at the start", () => {
    expect(read("src-tauri/Cargo.toml")).not.toMatch(/^tauri-plugin-updater\b/m);
  });

  it("lets the window check and install, and use nothing else of the crate", () => {
    const permissions: string[] = json("src-tauri/capabilities/default.json").permissions;

    expect(permissions.filter((name) => /^(helix|updater):/.test(name))).toEqual([
      "helix:allow-update-check",
      "helix:allow-update-install",
    ]);
  });

  it("verifies updates with a minisign key and fetches them over https", () => {
    const updater = json("src-tauri/tauri.conf.json").plugins.updater;

    expect(Buffer.from(updater.pubkey, "base64").toString()).toMatch(
      /^untrusted comment: minisign public key: .+\nRW/,
    );
    expect(updater.endpoints).toEqual([
      "https://github.com/GravionLabs/mcp-studio/releases/latest/download/latest.json",
    ]);
    expect(updater).not.toHaveProperty("dangerousInsecureTransportProtocol");
  });
});
