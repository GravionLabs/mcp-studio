import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { settle, textOf } from "../../../testing/screen";
import { ProxyPanel } from "./proxy-panel";

async function open(transport: "stdio" | "http", proxyBinary: string | null) {
  const ipc = fakeIpc({
    proxyInfo: { controlPort: 4000, proxyBinary, discoveryFile: "/proxy.json", httpPort: 38465 },
  });
  TestBed.configureTestingModule({ providers: [...ipc.providers, provideRouter([])] });
  const fixture = TestBed.createComponent(ProxyPanel);
  fixture.componentRef.setInput("serverName", "My Server");
  fixture.componentRef.setInput("transport", transport);
  await settle(fixture);
  return fixture.nativeElement as HTMLElement;
}

describe("the proxy panel of a server", () => {
  it("connects a client to a stdio server with --server", async () => {
    const panel = await open("stdio", "/opt/mcp-studio-proxy");

    expect(panel.querySelector("pre")?.textContent).toBe(
      "claude mcp add My-Server -- /opt/mcp-studio-proxy --server 'My Server'",
    );
    expect(textOf(panel)).toContain("Clients page");
    expect(textOf(panel)).toContain("listening on 127.0.0.1:4000");
  });

  it("connects a client to an HTTP server without the proxy program", async () => {
    const panel = await open("http", null);

    expect(panel.querySelector("pre")?.textContent).toContain(
      "http://127.0.0.1:38465/mcp/My%20Server",
    );
  });

  it("says when the proxy program is missing for a stdio server", async () => {
    const panel = await open("stdio", null);

    expect(textOf(panel)).toContain("program was not found");
    expect(textOf(panel)).not.toContain("listening on");
  });
});
