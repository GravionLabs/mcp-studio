// The social preview of the repository (`.github/social-preview.png`, #415) is also the `og:image` of
// the site. Without the file the site is built without one, rather than pointing at a missing image.
import { copyFileSync, existsSync } from "node:fs";
import { join } from "node:path";

export const SOCIAL_IMAGE = "social-preview.png";

/** The meta tags of the preview image at `url`; none when there is no file at `source`. */
export function socialImageHead(source: string, url: string) {
  if (!existsSync(source)) return [];
  return [
    { tag: "meta" as const, attrs: { property: "og:image", content: url } },
    { tag: "meta" as const, attrs: { name: "twitter:image", content: url } },
  ];
}

/** Puts the image of `source` into the built site at `folder`, when there is one. */
export function copySocialImage(source: string, folder: string) {
  if (existsSync(source)) copyFileSync(source, join(folder, SOCIAL_IMAGE));
}
