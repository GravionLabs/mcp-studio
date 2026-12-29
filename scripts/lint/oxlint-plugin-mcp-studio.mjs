/**
 * MCP Studio's own oxlint rules (an oxlint JS plugin, `jsPlugins` in `.oxlintrc.json`).
 *
 * `mcp-studio/no-inline-template` (#321): a `@Component` keeps its template in a sibling `.html`
 * file (`templateUrl`), so ESLint, which lints `**\/*.html` only, sees every template.
 * `mcp-studio/no-inline-styles` (#549): it keeps its styles in a sibling `.css` file (`styleUrl`), so
 * Stylelint, which lints CSS files only, sees every style.
 * `.oxlintrc.json` turns both off for spec files, whose test hosts may keep them inline.
 */
/** Reports the property `name` of a `@Component` decorator with the message `messageId`. */
function reportProperty(context, name, messageId) {
  return {
    Decorator(node) {
      const call = node.expression;
      if (call?.type !== "CallExpression" || call.callee?.name !== "Component") return;
      const meta = call.arguments[0];
      if (meta?.type !== "ObjectExpression") return;
      for (const prop of meta.properties) {
        const key = prop.type === "Property" ? prop.key : null;
        if ((key?.type === "Identifier" ? key.name : key?.value) === name) {
          context.report({ node: prop, messageId });
        }
      }
    },
  };
}

const noInlineTemplate = {
  meta: {
    type: "problem",
    docs: { description: "Disallow an inline template in a @Component decorator." },
    messages: {
      inline: "Put the component template in a sibling .html file and use templateUrl (#321).",
    },
    schema: [],
  },
  create: (context) => reportProperty(context, "template", "inline"),
};

const noInlineStyles = {
  meta: {
    type: "problem",
    docs: { description: "Disallow inline styles in a @Component decorator." },
    messages: {
      inline: "Put the component styles in a sibling .css file and use styleUrl (#549).",
    },
    schema: [],
  },
  create: (context) => reportProperty(context, "styles", "inline"),
};

export default {
  meta: { name: "mcp-studio" },
  rules: { "no-inline-styles": noInlineStyles, "no-inline-template": noInlineTemplate },
};
