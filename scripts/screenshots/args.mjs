// The command line of `pnpm screenshots [name...] [--out <dir>]`.

export const DEFAULT_OUT = "site/public/screenshots";

/**
 * The views to shoot (all of them without a name) and the folder to write to. Throws on an unknown
 * view or option, so a typo does not shoot the wrong pictures.
 *
 * @param {string[]} args
 * @param {string[]} known names of the views
 */
export function parseArgs(args, known) {
  let out = DEFAULT_OUT;
  const wanted = [];
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    // pnpm hands its separator on.
    if (arg === "--") continue;
    if (arg === "--out") {
      const value = args[++i];
      if (!value || value.startsWith("--")) throw new Error("--out needs a folder");
      out = value;
    } else if (arg.startsWith("--")) {
      throw new Error(`unknown option: ${arg}`);
    } else if (known.includes(arg)) {
      wanted.push(arg);
    } else {
      throw new Error(`unknown view: ${arg} (${known.join(", ")})`);
    }
  }
  return { out, names: wanted.length ? known.filter((n) => wanted.includes(n)) : [...known] };
}
