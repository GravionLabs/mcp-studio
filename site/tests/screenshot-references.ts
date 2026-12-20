/**
 * The file names of the screenshots a page names (`<view>-<theme>.png`, however the path before it
 * looks), in the order of the page.
 */
export function screenshotReferences(text: string): string[] {
  return [...text.matchAll(/[\w-]+-(?:light|dark)\.png/g)].map((m) => m[0]);
}
