// `skelpy move orders.place billing.place`: a declaration moved to another module, with every file that names it
// rewritten, and the `was` that keeps the log readable written on it. Nothing is written until the program, as it
// would be after the move, compiles and its tests compile; an import that the move made and nothing uses is taken
// away, as the compiler says. A view that names them is rewritten as a module is, in its setup and its template.
// See docs/design/modules.md.
import { lex, type Tok } from "../syntax/lexer.ts";
import { parse, type Item } from "../syntax/parser.ts";
import { parseView, viewCode } from "../syntax/view.ts";
import { CompileError, CompileErrors } from "../errors/errors.ts";
import { programUnits, resolveProgram, type Tree } from "../package/package.ts";

// The kinds whose name is in the log or in a window: they keep a `was`.
const STORED = new Set(["shared", "effect", "record", "enum", "secret", "gate", "screen"]);

export type Moved = { files: Map<string, string>; created: string[]; said: string[] };

export class MoveError extends Error {}

type ImportItem = Item & { k: "import" };

function fileOf(module: string, entry: string): string {
  return module === "" ? entry : `${module.split(".").join("/")}.sky`;
}

// `orders.place` is the declaration `place` of the module `orders`; `place` alone is one of the program's file.
function split(name: string): { module: string; name: string } {
  const dot = name.lastIndexOf(".");
  return dot < 0 ? { module: "", name } : { module: name.slice(0, dot), name: name.slice(dot + 1) };
}

function isView(file: string): boolean {
  return file.endsWith(".skyview");
}

// The declarations of a file: a module's, or a view's setup.
function itemsOf(text: string, file: string): Item[] {
  return isView(file) ? parseView(text, file) : parse(text, file);
}

// Every token of a file, those inside the holes of its strings too, each with its place in the text: of a module, the
// whole text; of a view, the code of its setup and of its template, where each piece is written.
function tokens(text: string, file = ""): Tok[] {
  const out: Tok[] = [];
  const walk = (list: Tok[]) => {
    for (const tok of list) {
      if (tok.k === "eof") continue;
      out.push(tok);
      if (tok.k === "str") for (const part of tok.parts) if (part.k === "hole") walk(lex(part.src, undefined, part.span));
    }
  };
  if (isView(file)) for (const piece of viewCode(text, file)) walk(lex(piece.src, undefined, piece.at));
  else walk(lex(text));
  return out;
}

function offsets(text: string): number[] {
  const starts = [0];
  for (let i = 0; i < text.length; i++) if (text[i] === "\n") starts.push(i + 1);
  return starts;
}

type Edit = { from: number; to: number; text: string };

function apply(text: string, edits: Edit[]): string {
  let out = text;
  for (const edit of [...edits].sort((a, b) => b.from - a.from)) out = out.slice(0, edit.from) + edit.text + out.slice(edit.to);
  return out;
}

// The lines a top-level declaration takes: from the comment lines just above it to the line before the next one,
// without the blank lines at its end.
function itemLines(lines: string[], items: Item[], item: Item): { first: number; last: number } {
  const start = item.span.line - 1;
  const later = items.map((other) => other.span.line - 1).filter((line) => line > start);
  const same = items.filter((other) => other !== item && other.span.line - 1 === start);
  if (same.length) throw new MoveError(`line ${start + 1} holds more than one declaration; write each on its own line first`);
  let last = (later.length ? Math.min(...later) : lines.length) - 1;
  while (last > start && lines[last]!.trim() === "") last--;
  // A comment just above the next declaration is that one's, not this one's.
  while (last > start && lines[last]!.trim().startsWith("//")) last--;
  let first = start;
  while (first > 0 && lines[first - 1]!.trim().startsWith("//")) first--;
  return { first, last };
}

// Where `was` goes: at the end of a declaration without a body, before the brace that opens one.
function withWas(text: string, kind: string, old: string): string {
  const has = /\bwas\s+[A-Za-z_][\w.]*(\s*,\s*[A-Za-z_][\w.]*)*/.exec(text);
  if (has) return text.slice(0, has.index + has[0].length) + `, ${old}` + text.slice(has.index + has[0].length);
  if (kind === "shared" || kind === "secret") return `${text.trimEnd()} was ${old}`;
  let depth = 0;
  let quote = false;
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (quote) {
      if (c === "\\") i++;
      else if (c === '"') quote = false;
      continue;
    }
    if (c === '"') quote = true;
    else if (c === "(" || c === "[") depth++;
    else if (c === ")" || c === "]") depth--;
    else if (c === "/" && text[i + 1] === "/") i = text.indexOf("\n", i) < 0 ? text.length : text.indexOf("\n", i);
    else if (c === "{" && depth === 0) return `${text.slice(0, i).trimEnd()} was ${old} ${text.slice(i)}`;
  }
  throw new MoveError(`the declaration has no body where was could go`);
}

// The text of an import as the program writes it.
function importText(item: { module: string; as?: string; names?: { name: string; as: string }[]; exported?: boolean }): string {
  const head = `${item.exported ? "export " : ""}import ${item.module}`;
  if (item.names) return `${head} { ${item.names.map((n) => (n.as === n.name ? n.name : `${n.name} as ${n.as}`)).join(", ")} }`;
  return item.as ? `${head} as ${item.as}` : head;
}

// The range of an import statement in its text, from `export` or `import` to its last token.
function importRange(text: string, toks: Tok[], item: ImportItem): { from: number; to: number } {
  const lines = offsets(text);
  const at = (tok: Tok) => lines[tok.span.line - 1]! + tok.span.col - 1;
  const index = toks.findIndex((tok) => tok.span.line === item.span.line && tok.span.col === item.span.col);
  if (index < 0) throw new MoveError(`the import of ${item.module} was not found where it is written`);
  let start = index;
  if (toks[index - 1]?.k === "kw" && toks[index - 1]!.k === "kw" && (toks[index - 1] as { s: string }).s === "export" && toks[index - 1]!.span.line === item.span.line) start = index - 1;
  let end = index + 1;
  // The module's name, its dots, and `as alias` or `{ ... }`.
  while (toks[end + 1] && toks[end + 1]!.k === "sym" && (toks[end + 1] as { s: string }).s === "." ) end += 2;
  const next = toks[end + 1];
  if (next?.k === "kw" && next.s === "as") end += 2;
  else if (next?.k === "sym" && next.s === "{") {
    end += 1;
    while (toks[end] && !(toks[end]!.k === "sym" && (toks[end] as { s: string }).s === "}")) end++;
  }
  const last = toks[end]!;
  const lastText = last.k === "sym" || last.k === "id" || last.k === "kw" ? last.s.length : 1;
  return { from: at(toks[start]!), to: at(last) + lastText };
}

// Where a new import goes: after the last import or use of the file, or at its top; in a view, inside its setup.
function addImports(text: string, items: Item[], adds: string[], file = ""): string {
  if (adds.length === 0) return text;
  const lines = text.split("\n");
  const heads = items.filter((item) => item.k === "import" || item.k === "use");
  if (isView(file)) adds = adds.map((add) => `  ${add}`);
  if (heads.length === 0 && isView(file)) {
    lines.splice(lines.findIndex((line) => /^\s*<skelpy\b/.test(line)) + 1, 0, ...adds);
    return lines.join("\n");
  }
  if (heads.length === 0) return `${adds.join("\n")}\n\n${text}`;
  const after = Math.max(...heads.map((item) => item.span.line));
  // An import may take more than one line: the new ones go after the line that closes it.
  let line = after - 1;
  while (line < lines.length - 1 && lines[line]!.includes("{") && !lines[line]!.includes("}")) line++;
  lines.splice(line + 1, 0, ...adds);
  return lines.join("\n");
}

// `from` is one declaration or several of one module, `orders.place,orders.Order`; `to` is the module they go to,
// `billing`, or, for one declaration, its name there, `billing.place`, which keeps the name.
export function moveDeclaration(tree: Tree, entry: string, from: string, to: string): Moved {
  const source = tree.read(entry);
  if (source === null) throw new MoveError(`no file ${entry}`);
  const named = from.split(",").map((one) => split(one.trim()));
  const oldModule = named[0]!.module;
  if (named.some((one) => one.module !== oldModule)) throw new MoveError("what moves together is in one module");
  const names = named.map((one) => one.name);
  const target = split(to);
  const nowModule = names.length === 1 && target.name === names[0] ? target.module : to;
  if (!/^([a-z][a-z0-9_]*(\.[a-z][a-z0-9_]*)*)?$/.test(nowModule)) throw new MoveError(`${to} is not a module: a module is named by its path, in lower case, as billing or billing.invoices`);
  if (oldModule === nowModule) throw new MoveError(`${from} is in ${fileOf(oldModule, entry)} already`);
  const { files: read } = programUnits(source, tree, entry, true);
  const texts = new Map<string, string>([[entry, source], ...read]);
  const oldFile = fileOf(oldModule, entry);
  const newFile = fileOf(nowModule, entry);
  const oldText = texts.get(oldFile);
  if (oldText === undefined) throw new MoveError(`${oldFile} is not a file of the program`);
  const oldItems = parse(oldText, oldFile);
  const items = names.map((name) => {
    const found = oldItems.find((one) => one.k !== "import" && one.k !== "use" && one.k !== "test" && one.k !== "every" && "name" in one && one.name === name);
    if (!found) throw new MoveError(`${oldFile} has no declaration ${name}`);
    return found as Item & { name: string };
  });
  const moved = [...items, ...oldItems.filter((one) => one.k === "migrate" && names.includes(one.record))];
  const canon = (name: string) => (oldModule ? `${oldModule}.${name}` : name);

  // The text that moves, with `was` where its name is stored, and `export` where another file will name it.
  const lines = oldText.split("\n");
  const ranges = moved.map((one) => itemLines(lines, oldItems, one));
  const carried = moved.map((one, i) => {
    const text = lines.slice(ranges[i]!.first, ranges[i]!.last + 1).join("\n");
    return items.includes(one as Item & { name: string }) && STORED.has(one.k) ? withWas(text, one.k, canon((one as { name: string }).name)) : text;
  });
  const keep = lines.filter((_, i) => !ranges.some((range) => i >= range.first && i <= range.last));
  let rest = keep.join("\n").replace(/\n{3,}/g, "\n\n").replace(/^\n+/, "");

  // Which files name them, and how: through an import of their names, or through their module.
  const newAlias = nowModule.split(".").at(-1) ?? "";
  const changed = new Map<string, string>();
  const created: string[] = [];
  const said: string[] = [];
  const neededBy = new Set<string>();
  // A view names the program's own file by its name, as it imports any module.
  const entryName = entry.replace(/\.sky$/, "").split("/").join(".");
  const moduleOf = (file: string, module: string) => (isView(file) && module === entryName ? "" : module);
  const written = (file: string, module: string) => (isView(file) && module === "" ? entryName : module);
  for (const [file, text] of texts) {
    if (file === oldFile || file === newFile || !(file.endsWith(".sky") || isView(file))) continue;
    const fileItems = itemsOf(text, file);
    const toks = tokens(text, file);
    const edits: Edit[] = [];
    const adds: string[] = [];
    for (const imp of fileItems.filter((one): one is ImportItem => one.k === "import" && moduleOf(file, one.module) === oldModule)) {
      if (imp.names) {
        const taken = imp.names.filter((n) => names.includes(n.name));
        if (taken.length === 0) continue;
        const left = imp.names.filter((n) => !names.includes(n.name));
        edits.push({ ...lineOf(text, file, importRange(text, toks, imp), left.length > 0), text: left.length ? importText({ ...imp, names: left }) : "" });
        adds.push(importText({ module: written(file, nowModule), names: taken }));
        for (const n of taken) neededBy.add(n.name);
      } else {
        const alias = imp.as ?? imp.module.split(".").at(-1)!;
        const starts = offsets(text);
        let uses = 0;
        let others = 0;
        for (let i = 0; i + 2 < toks.length; i++) {
          const a = toks[i]!;
          const dot = toks[i + 1]!;
          const b = toks[i + 2]!;
          if (a.k !== "id" || a.s !== alias || dot.k !== "sym" || dot.s !== "." || (b.k !== "id" && b.k !== "kw")) continue;
          if (!names.includes(b.s)) {
            others++;
            continue;
          }
          uses++;
          neededBy.add(b.s);
          const at = starts[a.span.line - 1]! + a.span.col - 1;
          if (text.slice(at, at + alias.length) !== alias) throw new MoveError(`${file}:${a.span.line}: ${alias}.${b.s} is not where it was read; rename it by hand`);
          edits.push({ from: at, to: at + alias.length, text: newAlias });
        }
        if (uses === 0) continue;
        if (!fileItems.some((one) => one.k === "import" && moduleOf(file, one.module) === nowModule && !one.names && (one.as ?? newAlias) === newAlias)) adds.push(importText({ module: written(file, nowModule) }));
        if (others === 0) edits.push({ ...lineOf(text, file, importRange(text, toks, imp), false), text: "" });
      }
    }
    if (edits.length || adds.length) {
      const next = apply(text, edits).replace(/\n{3,}/g, "\n\n").replace(/^\n+/, "");
      changed.set(file, addImports(next, itemsOf(next, file), adds, file));
      said.push(`${file}: names them in ${newFile}`);
    }
  }
  if (nowModule === "" && neededBy.size) throw new MoveError(`other files name ${[...neededBy].join(", ")}, and no file imports the program's own file; move to a module`);

  // The file they leave still names them, if anything there does; so may its test file.
  const usesOf = (text: string) => {
    const toks = tokens(text);
    return names.filter((name) => toks.some((tok, i) => tok.k === "id" && tok.s === name && !(toks[i - 1]?.k === "sym" && (toks[i - 1] as { s: string }).s === ".")));
  };
  const stillUsed = usesOf(rest);
  const oldTest = oldModule === "" ? entry.replace(/\.sky$/, ".test.sky") : `${oldModule.split(".").join("/")}.test.sky`;
  const testText = texts.get(oldTest);
  const testUses = testText === undefined ? [] : usesOf(testText);
  if ((stillUsed.length || testUses.length) && nowModule === "") throw new MoveError(`${oldFile} still names ${[...stillUsed, ...testUses].join(", ")}, and a module does not import the program's own file`);
  items.forEach((one, i) => {
    const wanted = neededBy.has(one.name) || stillUsed.includes(one.name) || testUses.includes(one.name) || ("exported" in one && one.exported === true);
    if (wanted && !/^(\s*\/\/.*\n)*\s*export\s/.test(carried[i]!)) carried[i] = carried[i]!.replace(/^((?:\s*\/\/.*\n)*\s*)/, "$1export ");
  });
  const toImport = (used: string[]) => importText({ module: nowModule, names: used.map((name) => ({ name, as: name })) });
  if (stillUsed.length) rest = addImports(rest, parse(rest, oldFile), [toImport(stillUsed)]);
  if (testUses.length) changed.set(oldTest, addImports(testText!, parse(testText!, oldTest), [toImport(testUses)]));

  // What the moved text names of the file it left comes with it, by an import of that file or of what it imported.
  const carriedToks = tokens(carried.join("\n"));
  const isDot = (tok: Tok | undefined) => tok?.k === "sym" && tok.s === ".";
  const words = new Set(carriedToks.filter((tok, i) => tok.k === "id" && !isDot(carriedToks[i - 1])).map((tok) => (tok as { s: string }).s));
  const qualified = new Set(carriedToks.filter((tok, i) => tok.k === "id" && isDot(carriedToks[i + 1])).map((tok) => (tok as { s: string }).s));
  const brought: string[] = [];
  const own = oldItems.filter((one) => !moved.includes(one) && "name" in one && one.k !== "test" && one.k !== "every") as (Item & { name: string })[];
  const fromOld = own.filter((one) => words.has(one.name)).map((one) => one.name);
  // An enum's tags are names of the file too, and come with their enum.
  for (const one of own) if (one.k === "enum" && !fromOld.includes(one.name) && one.tags.some((tag) => words.has(tag))) fromOld.push(one.name);
  if (fromOld.length) {
    if (oldModule === "") throw new MoveError(`what moves names ${fromOld.join(", ")} of the program's own file, which no module imports; move ${fromOld.length === 1 ? "it" : "them"} too`);
    const hidden = own.filter((one) => fromOld.includes(one.name) && !("exported" in one && one.exported));
    if (hidden.length) throw new MoveError(`what moves names ${hidden.map((one) => one.name).join(", ")}, private to ${oldFile}; export ${hidden.length === 1 ? "it" : "them"}, or move ${hidden.length === 1 ? "it" : "them"} too`);
    brought.push(importText({ module: oldModule, names: fromOld.map((name) => ({ name, as: name })) }));
  }
  for (const imp of oldItems.filter((one): one is ImportItem => one.k === "import")) {
    // What the file imported of the module the declarations go to is that module's own.
    if (imp.module === nowModule) continue;
    if (imp.names) {
      const taken = imp.names.filter((n) => words.has(n.as));
      if (taken.length) brought.push(importText({ module: imp.module, names: taken }));
    } else if (qualified.has(imp.as ?? imp.module.split(".").at(-1)!)) brought.push(importText({ module: imp.module, ...(imp.as ? { as: imp.as } : {}) }));
  }
  for (const use of oldItems.filter((one): one is Item & { k: "use" } => one.k === "use")) {
    const alias = use.as ?? use.package.split(".").at(-1)!;
    if ((use.names && use.names.some((n) => words.has(n.as))) || qualified.has(alias)) said.push(`${newFile}: write the use of ${use.package} it needs, as ${oldFile} has it`);
  }

  const there = texts.get(newFile) ?? tree.read(newFile);
  let newText: string;
  if (there === null || there === undefined) {
    created.push(newFile);
    newText = `${brought.length ? `${brought.join("\n")}\n\n` : ""}${carried.join("\n\n")}\n`;
  } else {
    let thereText = there;
    let carriedText = carried.join("\n\n");
    let wanted = brought;
    // The file they go to may import the module they leave whole, `import seats`: what it named through it,
    // `seats.give_back`, is now its own and named bare, and what the moved text names of the file it left is named
    // through that import, `seats.seats`, and not imported again by name, where it would hide the module's name.
    const whole = parse(there, newFile).find((one): one is ImportItem => one.k === "import" && one.module === oldModule && !one.names);
    if (whole && oldModule !== "") {
      const alias = whole.as ?? oldModule.split(".").at(-1)!;
      thereText = apply(there, qualifiedUses(there, newFile, alias, names).map((at) => ({ from: at, to: at + alias.length + 1, text: "" })));
      if (fromOld.length) {
        const starts = offsets(carriedText);
        const toks = tokens(carriedText);
        const edits = toks.flatMap((tok, i) => (tok.k === "id" && fromOld.includes(tok.s) && !isDot(toks[i - 1]) ? [{ from: starts[tok.span.line - 1]! + tok.span.col - 1, to: starts[tok.span.line - 1]! + tok.span.col - 1, text: `${alias}.` }] : []));
        carriedText = apply(carriedText, edits);
        const byName = importText({ module: oldModule, names: fromOld.map((name) => ({ name, as: name })) });
        wanted = brought.filter((line) => line !== byName);
      }
    }
    const thereItems = parse(thereText, newFile);
    const present = new Set(thereItems.filter((one): one is ImportItem => one.k === "import").map((one) => importText(one)));
    newText = `${addImports(thereText, thereItems, wanted.filter((line) => !present.has(line))).trimEnd()}\n\n${carriedText}\n`;
  }
  // The file they leave ends as a file ends, also when what moved was its last declaration.
  changed.set(oldFile, `${rest.trimEnd()}\n`);
  changed.set(newFile, newText);
  const stored = items.filter((one) => STORED.has(one.k));
  said.unshift(`${names.join(", ")} moved to ${newFile}${stored.length ? `, with was ${stored.map((one) => canon(one.name)).join(", ")}` : ""}`);
  const now = { module: nowModule };
  const old = { name: names.join(", ") };

  // The program as it would be, compiled with its tests; imports the move added and nothing uses are taken away.
  const all = new Map(texts);
  for (const [file, text] of changed) all.set(file, text);
  for (let round = 0; ; round++) {
    const memory = overlay(tree, all);
    try {
      resolveProgram(all.get(entry)!, memory, entry, true);
      // A module that no file imports is not part of the program, and what moved there would be lost.
      if (!programUnits(all.get(entry)!, memory, entry).units.some((unit) => unit.path === now.module)) {
        throw new MoveError(`no file would import ${now.module}, so ${old.name} would leave the program; nothing was written`);
      }
      break;
    } catch (err) {
      if (!(err instanceof CompileError)) throw err;
      const errors = err instanceof CompileErrors ? err.all : [err];
      const unused = errors.filter((one) => /^nothing in this file uses /.test(one.reason));
      if (round > 3 || unused.length === 0 || unused.length !== errors.length) {
        throw new MoveError(`after the move the program would not compile, so nothing was written:\n${errors.map((one) => `${one.span.file ?? entry}:${one.span.line}:${one.span.col}: ${one.reason}`).join("\n")}`);
      }
      for (const one of unused) {
        const file = one.span.file ?? entry;
        const text = all.get(file);
        if (text === undefined) continue;
        all.set(file, dropUnused(text, file, one));
        changed.set(file, all.get(file)!);
      }
    }
  }
  return { files: changed, created, said };
}

// An import the compiler says nothing uses, or the names of it that nothing uses, taken away.
function dropUnused(text: string, file: string, error: CompileError): string {
  const items = itemsOf(text, file);
  const imp = items.find((one): one is ImportItem => one.k === "import" && one.span.line === error.span.line && one.span.col === error.span.col);
  if (!imp) return text;
  const toks = tokens(text, file);
  const range = importRange(text, toks, imp);
  const listed = /^nothing in this file uses (.+) from /.exec(error.reason);
  if (!imp.names || !listed || error.reason.startsWith("nothing in this file uses what")) return apply(text, [{ ...lineOf(text, file, range, false), text: "" }]).replace(/^\n+/, "").replace(/\n{3,}/g, "\n\n");
  const unused = new Set(listed[1]!.split(", "));
  const left = imp.names.filter((n) => !unused.has(n.as));
  return apply(text, [{ ...lineOf(text, file, range, left.length > 0), text: left.length ? importText({ ...imp, names: left }) : "" }]).replace(/\n{3,}/g, "\n\n");
}

// An import taken away from a view takes its line with it, which its setup indents; one written again keeps it.
function lineOf(text: string, file: string, range: { from: number; to: number }, kept: boolean): { from: number; to: number } {
  if (kept || !isView(file)) return range;
  const start = text.lastIndexOf("\n", range.from - 1) + 1;
  const end = text.indexOf("\n", range.to);
  if (text.slice(start, range.from).trim() || text.slice(range.to, end < 0 ? text.length : end).trim()) return range;
  return { from: start, to: end < 0 ? text.length : end + 1 };
}

// Where a file names one of `names` through a module's alias, `alias.name`: the offset of each alias.
function qualifiedUses(text: string, file: string, alias: string, names: string[]): number[] {
  const starts = offsets(text);
  const toks = tokens(text, file);
  const out: number[] = [];
  for (let i = 0; i + 2 < toks.length; i++) {
    const [a, dot, b] = [toks[i]!, toks[i + 1]!, toks[i + 2]!];
    if (a.k === "id" && a.s === alias && dot.k === "sym" && dot.s === "." && b.k === "id" && names.includes(b.s)) out.push(starts[a.span.line - 1]! + a.span.col - 1);
  }
  return out;
}

// The program's files as they would be, over the folder as it is.
function overlay(tree: Tree, files: Map<string, string>): Tree {
  return {
    read: (path) => (files.has(path) ? files.get(path)! : tree.read(path)),
    list: (dir) => {
      const prefix = dir ? `${dir}/` : "";
      const names = new Set(tree.list(dir));
      for (const path of files.keys()) if (path.startsWith(prefix)) names.add(path.slice(prefix.length).split("/")[0]!);
      return [...names].sort();
    },
    // An asset a view names, a stylesheet or an image, is read as bytes, and is there as it is.
    ...(tree.bytes ? { bytes: (path: string) => (files.has(path) ? new TextEncoder().encode(files.get(path)!) : tree.bytes!(path)) } : {}),
    ...(tree.at ? { at: (relative: string) => tree.at!(relative) } : {}),
  };
}
