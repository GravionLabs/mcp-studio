import { join, resolve } from "node:path";
import { build, serve } from "../scripts/screenshots/app.mjs";

/** Builds the demo once and serves it for all workers; `APP_URL` tells them where. */
export default async function globalSetup(): Promise<() => void> {
  const output = join(resolve(import.meta.dirname, ".."), "tmp/e2e-app");
  const { server, url } = await serve(build(output));
  process.env["APP_URL"] = url;
  return () => {
    server.close();
  };
}
