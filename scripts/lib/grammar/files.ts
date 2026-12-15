// The files of the programs of the conformance suite that the grammar is of, each with its rule: a module, a view,
// or an icon of an `icons` folder.
import { Glob } from "bun";
import { join } from "node:path";

export type Entry = "module" | "view" | "icon";

export function entryOf(path: string): Entry | undefined {
  if (path.endsWith(".sky")) return "module";
  if (path.endsWith(".skyview")) return "view";
  if (/(^|\/)icons\/[^/]+\.svg$/.test(path)) return "icon";
  return undefined;
}

// `name` is the file's path from `root`, with `/` on every system, as the compiler names a file.
export function programFiles(root: string): { path: string; name: string; entry: Entry }[] {
  const out: { path: string; name: string; entry: Entry }[] = [];
  for (const found of new Glob("**/*.{sky,skyview,svg}").scanSync(root)) {
    const name = found.replaceAll("\\", "/");
    const entry = entryOf(name);
    if (entry) out.push({ path: join(root, found), name, entry });
  }
  return out.sort((a, b) => a.path.localeCompare(b.path));
}
