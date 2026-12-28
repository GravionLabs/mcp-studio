import { describe, expect, it } from "vitest";
import { describeEntry, describeHandshake, isChanged } from "./mocks.model";

describe("describeHandshake", () => {
  it("names the protocol version and the client of an initialize", () => {
    expect(
      describeHandshake({ method: "initialize", protocolVersion: "2025-06-18", client: "c 1" }),
    ).toBe("initialize (protocol 2025-06-18, client c 1)");
  });

  it("names the method alone when the request says no more", () => {
    expect(
      describeHandshake({ method: "server/discover", protocolVersion: null, client: null }),
    ).toBe("server/discover");
  });
});

describe("describeEntry", () => {
  it("names the target, or the method alone without one", () => {
    const entry = { position: 0, method: "tools/call", name: "add", durationMs: 1 };
    expect(describeEntry(entry)).toBe("tools/call add");
    expect(describeEntry({ ...entry, method: "tools/list", name: null })).toBe("tools/list");
  });
});

describe("isChanged", () => {
  it("sees a change of the parameters and of the response", () => {
    const stored = { params: "{}", response: '{"result":1}' };
    expect(isChanged(stored, { ...stored })).toBe(false);
    expect(isChanged(stored, { ...stored, params: "{ }" })).toBe(true);
    expect(isChanged(stored, { ...stored, response: "" })).toBe(true);
  });
});
