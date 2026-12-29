import { json } from "@codemirror/lang-json";
import { LanguageDescription } from "@codemirror/language";

/** The only language of the Helix code views. Import it in lazy code only: it brings CodeMirror. */
export const JSON_ONLY = [
  LanguageDescription.of({ name: "JSON", extensions: ["json"], support: json() }),
];
