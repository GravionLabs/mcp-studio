import { TestBed } from "@angular/core/testing";
import { provideRouter } from "@angular/router";
import { describe, expect, it } from "vitest";
import { fakeIpc } from "../../../testing/fake-ipc";
import { settle } from "../../../testing/screen";
import { InspectorPanel } from "./inspector-panel";

describe("InspectorPanel", () => {
  it("offers the methods of both lifecycles in the method filter", async () => {
    const ipc = fakeIpc({ messagesQuery: [], serverList: [], pricesList: [] });
    TestBed.configureTestingModule({ providers: [provideRouter([]), ...ipc.providers] });

    const fixture = TestBed.createComponent(InspectorPanel);
    await settle(fixture);
    const page = fixture.nativeElement as HTMLElement;
    const options = Array.from(
      page.querySelectorAll<HTMLOptionElement>("select[aria-label=Method] option"),
      (option) => option.value,
    );

    expect(options).toEqual(expect.arrayContaining(["server/discover", "initialize"]));
  });
});
