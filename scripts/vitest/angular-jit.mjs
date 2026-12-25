// Lets Vitest load the components of `src/` for TestBed. The JIT compiler cannot fetch
// `templateUrl`, and it does not see `input()`, `output()` and `viewChild()` without the transform
// the Angular build applies. Styles are dropped: rendered tests assert text and controls, not looks.

import { angularJitApplicationTransform } from "@angular/compiler-cli";
import ts from "typescript";

const OPTIONS = {
  target: ts.ScriptTarget.ES2022,
  module: ts.ModuleKind.Preserve,
  experimentalDecorators: true,
  isolatedModules: true,
  useDefineForClassFields: false,
  noResolve: true,
  noLib: true,
  sourceMap: true,
  inlineSources: true,
};

/** `templateUrl` becomes an imported string, `styleUrl` and `styleUrls` go away. */
function inlineResources(code) {
  const imports = [];
  const inlined = code
    .replace(/\btemplateUrl:\s*(["'])(.+?)\1/g, (_, _quote, path) => {
      const name = `__template${imports.length}`;
      imports.push(`import ${name} from ${JSON.stringify(`${path}?raw`)};`);
      return `template: ${name}`;
    })
    .replace(/\bstyleUrls?:\s*(?:\[[^\]]*\]|(["']).+?\1),?/g, "");
  // On the first line, so the line numbers of the source stay.
  return imports.join("") + inlined;
}

function transpile(file, code) {
  const host = ts.createCompilerHost(OPTIONS);
  const source = ts.createSourceFile(file, code, OPTIONS.target, true);
  host.getSourceFile = (name) => (name === file ? source : undefined);
  const output = {};
  host.writeFile = (name, text) => {
    output[name.endsWith(".map") ? "map" : "code"] = text;
  };
  const program = ts.createProgram([file], OPTIONS, host);
  program.emit(source, undefined, undefined, false, {
    before: [angularJitApplicationTransform(program)],
  });
  return output;
}

/** @returns {import("vite").Plugin} */
export function angularJit() {
  return {
    name: "mcp-studio:angular-jit",
    enforce: "pre",
    transform(code, id) {
      if (!/\/src\/.*(?<!\.d)\.ts$/.test(id) || !code.includes("@angular/core")) return null;
      return transpile(id, inlineResources(code));
    },
  };
}
