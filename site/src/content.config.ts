// The pages stay where they are (`site/`, outside `src/content/docs`): a content collection with a
// `glob` loader reads them in place.
import { docsSchema } from "@astrojs/starlight/schema";
import { helixSchema } from "@gravionlabs/helix-starlight/schema";
import { glob } from "astro/loaders";
import { defineCollection } from "astro:content";

export const collections = {
  docs: defineCollection({
    loader: glob({ base: ".", pattern: "*.{md,mdx}" }),
    schema: docsSchema({ extend: helixSchema }),
  }),
};
