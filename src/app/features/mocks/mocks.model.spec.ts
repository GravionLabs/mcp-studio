import { describe, expect, it } from "vitest";
import { describeHandshake } from "./mocks.model";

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
