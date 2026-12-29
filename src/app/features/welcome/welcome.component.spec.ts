import { TestBed } from "@angular/core/testing";
import { Router, provideRouter } from "@angular/router";
import { describe, expect, it, vi } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { button, settle } from "../../../testing/screen";
import { Welcome } from "./welcome";

describe("Welcome", () => {
  it("adds the demo server and opens it", async () => {
    const ipc = fakeIpc({
      demoServerPath: null,
      serverAdd: (input) => ({ ...input, id: "demo", createdAt: 0, updatedAt: 0 }),
    });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });
    const navigate = vi.spyOn(TestBed.inject(Router), "navigate").mockResolvedValue(true);
    const fixture = TestBed.createComponent(Welcome);
    await settle(fixture);

    button(fixture.nativeElement as HTMLElement, "Try a demo server").click();
    await settle(fixture);

    expect(navigate).toHaveBeenCalledWith(["/servers", "demo"]);
  });
});
