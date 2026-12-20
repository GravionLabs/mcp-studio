// The public site: Astro Starlight with the Helix theme, reading the pages of `site/` in place.
import { fileURLToPath } from "node:url";
import starlight from "@astrojs/starlight";
import helixStarlight from "@gravionlabs/helix-starlight";
import { defineConfig } from "astro/config";
import starlightLinksValidator from "starlight-links-validator";
import { copySocialImage, SOCIAL_IMAGE, socialImageHead } from "./social-preview.ts";

// `/<repository>/` on GitHub Pages; the workflow sets SITE_BASE. The links of the pages are written
// with this default, so a build with another base fails the link check.
const base = process.env["SITE_BASE"] ?? "/mcp-studio/";
const prefix = base.replace(/\/$/, "");
const site = "https://gravionlabs.github.io";
const socialSource = fileURLToPath(new URL("../.github/social-preview.png", import.meta.url));
const REPO_URL = "https://github.com/GravionLabs/mcp-studio";

export default defineConfig({
  site,
  base,
  integrations: [
    {
      name: "mcp-studio-social-preview",
      hooks: {
        "astro:build:done": ({ dir }) => copySocialImage(socialSource, fileURLToPath(dir)),
      },
    },
    starlight({
      title: "MCP Studio",
      description:
        "A desktop app to register, test, inspect and trace Model Context Protocol (MCP) servers.",
      favicon: "/logo.png",
      head: socialImageHead(socialSource, `${site}${prefix}/${SOCIAL_IMAGE}`),
      social: [{ icon: "github", label: "GitHub", href: REPO_URL }],
      editLink: { baseUrl: `${REPO_URL}/edit/main/site/` },
      sidebar: [{ slug: "getting-started" }, { slug: "features" }],
      components: { Hero: "./src/components/Hero.astro" },
      plugins: [
        helixStarlight({
          // The ember of the app icon; a darker step on light ground.
          brand: { light: "#c2410c", dark: "#ff7a3d" },
          logo: "./public/logo.png",
          nav: [
            { text: "Getting started", link: "/getting-started/" },
            { text: "Features", link: "/features/" },
            { text: "Changelog", link: `${REPO_URL}/blob/main/CHANGELOG.md` },
            { text: "GitHub", link: REPO_URL },
          ],
        }),
        // A link that leads nowhere fails the build. The home link is not checked: the check knows
        // the page by its id only.
        starlightLinksValidator({
          exclude: ({ link }) => link === `${prefix}/`,
        }),
      ],
    }),
  ],
});
