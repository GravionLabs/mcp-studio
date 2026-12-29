import { Injector } from "@angular/core";
import { HxMessageService } from "@gravionlabs/helix-ui";
import { describe, expect, it } from "vitest";
import { ToastService } from "./toast.service";

const service = () =>
  Injector.create({ providers: [ToastService, HxMessageService] }).get(ToastService);

describe("ToastService", () => {
  it("adds toasts with increasing ids", () => {
    const toasts = service();
    const a = toasts.info("one");
    const b = toasts.success("two");
    expect(b).toBeGreaterThan(a);
    expect(toasts.toasts().map((t) => [t.kind, t.message])).toEqual([
      ["info", "one"],
      ["success", "two"],
    ]);
  });

  it("dismisses a toast by id, and ignores an id that is gone", () => {
    const toasts = service();
    const id = toasts.info("gone");
    toasts.info("stays");
    toasts.dismiss(id);
    toasts.dismiss(id);
    expect(toasts.toasts().map((t) => t.message)).toEqual(["stays"]);
  });

  it("keeps details of failures", () => {
    const toasts = service();
    toasts.fail("Could not connect", new Error("ENOENT"));
    toasts.fail("Odd", "plain string");
    const [a, b] = toasts.toasts();
    expect(a).toMatchObject({ kind: "error", detail: "ENOENT" });
    expect(b?.detail).toBe("plain string");
  });
});
