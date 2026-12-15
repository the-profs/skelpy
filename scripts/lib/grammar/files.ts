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

export function programFiles(root: string): { path: string; entry: Entry }[] {
  const out: { path: string; entry: Entry }[] = [];
  for (const path of new Glob("**/*.{sky,skyview,svg}").scanSync(root)) {
    const entry = entryOf(path.replaceAll("\\", "/"));
    if (entry) out.push({ path: join(root, path), entry });
  }
  return out.sort((a, b) => a.path.localeCompare(b.path));
}
