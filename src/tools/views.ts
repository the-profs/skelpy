// The move of a program's screens and components, written with the nodes of Skelpy, to `.skyview` files
// (docs/design/views.md), which `skelpy check --fix` makes. Each node becomes an element with a class of its own name,
// `<div class="sky-column">`, and its look a style, and `skelpy.css` gives those classes what the nodes looked like,
// so a program that is moved looks as it did and can then be styled as its authors want. The modules lose their
// screens and components, export what the views read of them, and the program becomes a folder with a `sky.json`.
// What a view cannot say as the nodes did is said in `notes`, by its place, and not left out in silence.
import type { SExpr } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import { showExpr, showParam } from "../syntax/show.ts";
import type { Action, Look, OldUi } from "../syntax/ui.ts";
import { programUnits, type Tree } from "../package/package.ts";
import type { Unit } from "../check/modules.ts";

export type Moved = { files: Map<string, string>; notes: string[] };

type Drawn = Item & ({ k: "old-screen" } | { k: "old-component" });

// The stylesheet that gives the classes of the old nodes what the nodes looked like.
export const SKELPY_CSS = `/* What the nodes of Skelpy looked like, for the views moved from them. A view's own CSS may replace any of it. */
body { font: 16px/1.4 system-ui, sans-serif; margin: 2rem; }
.sky-page, .sky-page * { box-sizing: border-box; }
.sky-page :is(p, button, input) { margin: 0; }
.sky-page :is(button, input) { font: inherit; }
.sky-page button { cursor: pointer; text-align: center; }
.sky-column, .sky-row, .sky-scroll { display: flex; flex-wrap: wrap; width: 100%; gap: var(--gap, 0px); }
.sky-column, .sky-form { flex-direction: column; align-items: stretch; }
.sky-form { display: flex; gap: var(--gap, 0px); }
.sky-row { align-items: center; }
.sky-scroll { overflow: auto; max-height: 70vh; touch-action: pan-y; }
.sky-contents { display: contents; }
.sky-table { border-collapse: separate; border-spacing: 0 8px; width: 100%; }
.sky-layer { position: fixed; inset: 10vh 10vw auto; margin: 0; background: var(--paper, #fff); border: 1px solid #ccc; padding: 1rem; }
.sky-field { display: flex; flex-direction: column; gap: 0.2rem; }
.sky-field input { width: 100%; }
.sky-label { font-size: 0.9em; color: #555; }
.sky-hint { color: #a33; font-size: 0.9em; }
.sky-invalid { display: none; }
[aria-invalid="true"] + .sky-invalid { display: block; }
@media (max-width: 640px) {
  .sky-row { flex-direction: column; }
  .sky-table :is(tr, td) { display: block; }
}
`;

// The files to write, each by its path in the program's folder, and the entry and the modules with their screens and
// components taken out; an empty `files` when the program has no screen or component of nodes.
export function moveToViews(tree: Tree, entry: string, name: string): Moved {
  const source = tree.read(entry);
  if (source === null) throw new Error(`${entry} is not there`);
  const { units } = programUnits(source, tree, entry);
  const files = new Map<string, string>();
  const notes: string[] = [];
  const drawnUnits = units.filter((unit) => !unit.view && !unit.internal && unit.items.some(isDrawn));
  if (drawnUnits.length === 0) return { files, notes };
  const entryName = entry.replace(/\.sky$/, "").split("/").join(".");
  const components = new Map<string, { unit: Unit; item: Item & { k: "old-component" } }>();
  for (const unit of units) for (const item of unit.items) if (item.k === "old-component") components.set(qualified(unit.path, item.name), { unit, item });
  // A view is named by its file, as its tag is, with a capital letter: `price_tag` is the view PriceTag. Two that
  // would be one name are said before anything is written.
  const named = new Map<string, string>();
  for (const unit of drawnUnits) {
    for (const item of unit.items) {
      if (!isDrawn(item)) continue;
      const before = named.get(viewName(item.name));
      if (before) throw new Error(`${before} and ${qualified(unit.path, item.name)} would both be the view ${viewName(item.name)}; rename one of them first`);
      named.set(viewName(item.name), qualified(unit.path, item.name));
    }
  }
  // The first screen of the entry is the one at `/`.
  const home = units.find((unit) => unit.path === "")?.items.find((item) => item.k === "old-screen");
  for (const unit of drawnUnits) {
    const file = unit.path === "" ? entry : `${unit.path.split(".").join("/")}.sky`;
    const text = unit.path === "" ? source : tree.read(file)!;
    const lines = text.split("\n");
    const folder = unit.path === "" ? "" : `${unit.path.split(".").join("/")}/`;
    const moduleName = unit.path === "" ? entryName : unit.path;
    const exported = new Set<string>();
    const cut: { first: number; last: number }[] = [];
    for (const item of unit.items) {
      if (!isDrawn(item)) continue;
      cut.push(itemLines(lines, unit.items, item));
      const writer = new Writer(unit, moduleName, components, notes, file, units);
      const view = writer.view(item, item === home);
      for (const used of writer.exported) exported.add(used);
      files.set(`${folder}${viewName(item.name)}.skyview`, view);
    }
    // The module without its screens and components and the imports only they used, and with what the views read of
    // it exported.
    for (const item of unit.items) {
      const left = leftImport(item, unit.items, lines, cut, units);
      if (left === undefined) continue;
      const range = importLines(lines, item);
      cut.push(left === null ? range : { ...range, first: range.first + 1 });
      if (left !== null) lines[range.first] = left;
    }
    const kept: string[] = [];
    lines.forEach((line, index) => {
      if (cut.some((range) => index >= range.first && index <= range.last)) return;
      const item = unit.items.find((one) => one.span.line - 1 === index && "name" in one && exported.has((one as { name: string }).name) && !("exported" in one && one.exported));
      kept.push(item ? line.replace(/^(\s*)/, "$1export ") : line);
    });
    files.set(file, kept.join("\n").replace(/\n{3,}/g, "\n\n"));
  }
  if (tree.read("sky.json") === null) files.set("sky.json", `${JSON.stringify({ name, version: "0.1.0", main: entry }, null, 2)}\n`);
  files.set("skelpy.css", SKELPY_CSS);
  return { files, notes };
}

// An import of a module that only its screens and components used: `null` when nothing left in the file names what it
// brings, the import written again with only the names still used when some are, and `undefined` when it stays as it
// is. What is left is read as words, outside comments, so an import is never taken from code that names it; one that
// a word in a text names and no code uses stays, and the check says so. An enum imported by name is used by its tags too.
function leftImport(item: Item, items: Item[], lines: string[], cut: { first: number; last: number }[], units: Unit[]): string | null | undefined {
  if ((item.k !== "import" && item.k !== "use") || (item.k === "import" && item.exported)) return undefined;
  if (item.names && item.names.length === 0) return undefined;
  const own = importLines(lines, item);
  const imports = items.filter((one) => one.k === "import" || one.k === "use").map((one) => importLines(lines, one));
  const words = new Set<string>();
  lines.forEach((line, index) => {
    if ([...imports, ...cut].some((range) => index >= range.first && index <= range.last)) return;
    for (const word of line.replace(/\/\/.*$/, "").match(/[A-Za-z_][A-Za-z0-9_]*/g) ?? []) words.add(word);
  });
  const from = item.k === "import" ? item.module : item.package;
  if (!item.names) return words.has(item.as ?? from.split(".").at(-1)!) ? undefined : null;
  const tags = (name: string) => units.find((unit) => unit.path === from)?.items.find((one): one is Item & { k: "enum" } => one.k === "enum" && one.name === name)?.tags ?? [];
  const used = item.names.filter((wanted) => words.has(wanted.as) || tags(wanted.name).some((tag) => words.has(tag)));
  if (used.length === item.names.length) return undefined;
  if (used.length === 0) return null;
  const indent = lines[own.first]!.match(/^\s*/)![0];
  return `${indent}${item.k} ${from} { ${used.map((wanted) => (wanted.as === wanted.name ? wanted.name : `${wanted.name} as ${wanted.as}`)).join(", ")} }`;
}

// The lines an import is written on: one, or until the brace that closes its names.
function importLines(lines: string[], item: Item): { first: number; last: number } {
  const first = item.span.line - 1;
  let last = first;
  if (lines[first]!.includes("{")) while (last < lines.length - 1 && !lines[last]!.includes("}")) last++;
  return { first, last };
}

// The flow whose rows a scroll holds: the first `for` over a flow inside it, through a table or a column.
function windowOf(ui: OldUi[]): string | undefined {
  for (const node of ui) {
    if (node.k === "for") {
      if (!node.source) return node.flow;
      continue;
    }
    const inner = node.k === "if" ? windowOf([...node.then, ...node.else]) : "children" in node ? windowOf(node.children) : undefined;
    if (inner) return inner;
  }
  return undefined;
}

// The inputs of a screen, wherever they are in it.
function inputsOf(ui: OldUi[]): Array<OldUi & { k: "input" }> {
  return ui.flatMap((node) => {
    if (node.k === "input") return [node];
    if (node.k === "if") return [...inputsOf(node.then), ...inputsOf(node.else)];
    return "children" in node ? inputsOf(node.children) : [];
  });
}

// The name of the view a screen or a component becomes: its words, each with a capital letter.
function viewName(name: string): string {
  return name
    .split("_")
    .filter((word) => word !== "")
    .map((word) => word[0]!.toUpperCase() + word.slice(1))
    .join("");
}

function isDrawn(item: Item): item is Drawn {
  return item.k === "old-screen" || item.k === "old-component";
}

function qualified(module: string, name: string): string {
  return module === "" ? name : `${module}.${name}`;
}

// The lines a declaration is written on, with the comments just above it, as `move` reads them.
function itemLines(lines: string[], items: Item[], item: Item): { first: number; last: number } {
  const start = item.span.line - 1;
  const later = items.map((other) => other.span.line - 1).filter((line) => line > start);
  let last = (later.length ? Math.min(...later) : lines.length) - 1;
  while (last > start && lines[last]!.trim() === "") last--;
  while (last > start && lines[last]!.trim().startsWith("//")) last--;
  let first = start;
  while (first > 0 && lines[first - 1]!.trim().startsWith("//")) first--;
  return { first, last };
}

// One screen or component written as a view: its setup, with the imports of what it reads, and its template.
class Writer {
  // The names of the module that the view reads, which the module exports, and the imports it needs.
  readonly exported = new Set<string>();
  private readonly imports = new Map<string, Set<string> | null>();
  private readonly views = new Set<string>();
  private readonly own: Set<string>;
  private readonly events = new Map<string, string>();
  // The local whose `if` shows what is being written, which a layer's Escape sets to false.
  private shownBy: string | null = null;
  private readonly uses_ = new Set<string>();
  private readonly usedNames = new Map<string, Set<string>>();

  constructor(
    private readonly unit: Unit,
    private readonly moduleName: string,
    private readonly components: Map<string, { unit: Unit; item: Item & { k: "old-component" } }>,
    private readonly notes: string[],
    private readonly file: string,
    private readonly units: Unit[],
  ) {
    this.own = new Set(unit.items.flatMap((item) => ("name" in item && !isDrawn(item) ? [(item as { name: string }).name] : [])));
  }

  view(item: Drawn, home: boolean): string {
    // An action a component is given is an event of its tag, `@more`, whose prop is `on_more`: known before its body
    // calls it.
    if (item.k === "old-component") for (const param of item.params) if (param.type.name === "Action" && !param.name.startsWith("on_")) this.events.set(param.name, `on_${param.name}`);
    const body = item.ui.map((node) => this.node(node, "    ", false)).join("\n");
    const root = item.k === "old-screen" ? `  <main class="sky-page">\n${body}\n  </main>` : item.ui.length === 1 && single(item.ui[0]!) ? body.replace(/^ {2}/gm, "") : `  <div class="sky-contents">\n${body}\n  </div>`;
    const setup: string[] = [];
    const head: string[] = [];
    if (item.k === "old-screen") {
      if (item.params.length) head.push(`  params(${item.params.map(showParam).join(", ")})`);
      if (item.allow) head.push(`  allow ${this.expr(item.allow)}`);
      for (const stmt of [...item.locals, ...item.presence]) head.push(`  ${this.stmt(stmt)}`);
      // An input held a local of its own name, which a view says.
      const declared = new Set([...item.params.map((param) => param.name), ...[...item.locals, ...item.presence].flatMap((stmt) => ("name" in stmt ? [(stmt as { name: string }).name] : []))]);
      for (const input of inputsOf(item.ui)) {
        if (declared.has(input.name)) continue;
        declared.add(input.name);
        head.push(`  local ${input.name} = ${input.kind === "Int" ? "0" : '""'}`);
      }
      // A screen whose name changes, as one of a module does, keeps the windows open on it by the name the log knew.
      const before = qualified(this.unit.path, item.name);
      const was = [...(item.was ?? []).map((one) => one.name), ...(viewName(item.name) !== before ? [before] : [])];
      if (was.length) head.push(`  was ${was.join(", ")}`);
    } else {
      if (item.params.length) head.push(`  props(${item.params.map((param) => showParam({ ...param, name: this.events.get(param.name) ?? param.name })).join(", ")})`);
      for (const param of item.params) this.type(param.type);
    }
    if (item.k === "old-screen") for (const param of item.params) this.type(param.type);
    for (const [module, names] of this.imports) setup.push(names ? `  import ${module} { ${[...names].sort().join(", ")} }` : `  import ${module}`);
    for (const line of this.uses_) setup.push(`  ${line}`);
    for (const [pkg, names] of this.usedNames) setup.push(`  use ${pkg} { ${[...names].sort().join(", ")} }`);
    for (const view of [...this.views].sort()) setup.push(`  import ${view}`);
    setup.push(`  style "skelpy.css"`);
    setup.push(...head);
    const open = item.k === "old-screen" ? `<skelpy setup screen${home ? " home" : ""}>` : "<skelpy setup>";
    return `${open}\n${setup.join("\n")}\n</skelpy>\n\n<template>\n${root}\n</template>\n`;
  }

  private note(at: { span: { line: number } }, what: string) {
    this.notes.push(`${this.file}:${at.span.line}: ${what}`);
  }

  private stmt(stmt: Stmt): string {
    if (stmt.k === "local" || stmt.k === "presence") return `${stmt.k} ${stmt.name} = ${this.expr(stmt.expr)}${stmt.k === "presence" && stmt.across ? " across" : ""}`;
    return "";
  }

  // An expression as the view writes it, with what it names of its module imported.
  private expr(e: SExpr): string {
    this.names(e);
    return showExpr(e);
  }

  private names(e: SExpr) {
    const visit = (x: SExpr) => {
      if (x.k === "name") this.uses(x.n);
      if (x.k === "call" || x.k === "preview") this.uses(x.name);
      if (x.k === "record") this.uses(x.name);
      if (x.k === "pending" || x.k === "refusal") this.uses(x.name);
      if (x.k === "is" && x.pattern.k === "tag") this.uses(x.pattern.name);
      for (const child of children(x)) visit(child);
    };
    visit(e);
  }

  private type(type: { name: string; arg?: { name: string; arg?: unknown } }) {
    this.uses(type.name);
    if (type.arg) this.type(type.arg as { name: string });
  }

  // A name the view reads: one of its module's, imported by name and exported; a member of a module the module
  // imports, by that import; or anything else, the language's own or bound in the view.
  private uses(name: string) {
    const dot = name.indexOf(".");
    if (dot < 0) {
      if (this.own.has(name)) {
        this.exported.add(name);
        this.importName(this.moduleName, name);
        return;
      }
      for (const item of this.unit.items) {
        if ((item.k !== "import" && item.k !== "use") || !item.names) continue;
        const found = item.names.find((one) => one.as === name);
        const written = found && (found.name === found.as ? found.name : `${found.name} as ${found.as}`);
        if (written && item.k === "import") this.importName(item.module, written);
        if (written && item.k === "use") this.usedNames.set(item.package, new Set([...(this.usedNames.get(item.package) ?? []), written]));
      }
    }
    // A module or a package by its name: `orders.place(2)`, or `orders` read as the receiver of a method.
    const alias = dot < 0 ? name : name.slice(0, dot);
    for (const item of this.unit.items) {
      // A package used by its name, `shop.base()`, is used by the view as the module used it.
      if (item.k === "use" && !item.names && (item.as ?? item.package.split(".").at(-1)) === alias) this.uses_.add(`use ${item.package}${item.as ? ` as ${item.as}` : ""}`);
      if (item.k === "import" && !item.names && (item.as ?? item.module.split(".").at(-1)) === alias) {
        const key = item.as && item.as !== item.module.split(".").at(-1) ? `${item.module} as ${item.as}` : item.module;
        if (!this.imports.has(key)) this.imports.set(key, null);
      }
    }
  }

  // Whether the pure a check names takes a parameter, found as the module finds it: its own, imported by name, or
  // through its module.
  private takesText(name: string): boolean {
    const dot = name.lastIndexOf(".");
    let module = this.unit.path;
    let member = name;
    if (dot >= 0) {
      const alias = name.slice(0, dot);
      member = name.slice(dot + 1);
      module = this.unit.items.flatMap((item) => (item.k === "import" && !item.names && (item.as ?? item.module.split(".").at(-1)) === alias ? [item.module] : []))[0] ?? alias;
    } else if (!this.own.has(name)) {
      for (const item of this.unit.items) {
        const found = item.k === "import" ? item.names?.find((one) => one.as === name) : undefined;
        if (found && item.k === "import") [module, member] = [item.module, found.name];
      }
    }
    const pure = this.units.find((unit) => unit.path === module)?.items.find((item): item is Item & { k: "pure" } => item.k === "pure" && item.name === member);
    return pure ? pure.params.length > 0 : true;
  }

  private importName(module: string, name: string) {
    const names = this.imports.get(module);
    if (names === null) return;
    if (names) names.add(name);
    else this.imports.set(module, new Set([name]));
  }

  private action(action: Action): string {
    switch (action.k) {
      case "call":
        if (this.events.has(action.name) && action.args.length === 0) return this.events.get(action.name)!;
        this.uses(action.name);
        return `${action.name}(${action.args.map((arg) => this.expr(arg)).join(", ")})`;
      case "assign":
        return `${action.name} = ${this.expr(action.expr)}`;
      case "go": {
        const target = this.screenTag(action.name);
        return `go ${target}${action.args.length ? `(${action.args.map((arg) => this.expr(arg)).join(", ")})` : ""}`;
      }
      case "back":
        return "back";
    }
  }

  // A screen or a component named from this module: of the same module, a view of the same folder; of another, a
  // view imported by its file.
  private screenTag(name: string): string {
    const dot = name.lastIndexOf(".");
    if (dot < 0) return viewName(name);
    const alias = name.slice(0, dot);
    const member = viewName(name.slice(dot + 1));
    const module = this.unit.items.find((item): item is Item & { k: "import" } => item.k === "import" && !item.names && (item.as ?? item.module.split(".").at(-1)) === alias)?.module ?? alias;
    this.views.add(`${module}.${member}`);
    return member;
  }

  private look(look: Look | undefined, extra: string[] = []): string {
    const style = [...extra];
    if (look?.ink) style.push(`color: ${look.ink}`);
    if (look?.paper) style.push(`background: ${look.paper}`, "border: 0");
    if (look?.pad !== undefined) style.push(`padding: ${look.pad}px`);
    if (look?.radius !== undefined) style.push(`border-radius: ${look.radius}px`);
    if (look?.size !== undefined) style.push(`font-size: ${look.size}px`);
    if (look?.cap !== undefined) style.push(`max-width: ${look.cap}px`);
    if (look?.grow !== undefined) style.push(`flex-grow: ${look.grow}`);
    return (style.length ? ` style="${style.join("; ")}"` : "") + (look?.face ? ` data-face="${look.face}"` : "");
  }

  private node(node: OldUi, pad: string, inTable: boolean): string {
    const inner = (nodes: OldUi[], table = inTable) => nodes.map((child) => this.node(child, `${pad}  `, table)).join("\n");
    const gap = "gap" in node && node.gap > 0 ? [`--gap: ${node.gap}px`] : [];
    switch (node.k) {
      case "column":
        return `${pad}<div class="sky-column"${this.look(node.look, gap)}>\n${inner(node.children, false)}\n${pad}</div>`;
      case "row":
        if (inTable) return `${pad}<tr${this.look(node.look)}>\n${inner(node.children, true)}\n${pad}</tr>`;
        return `${pad}<div class="sky-row"${this.look(node.look, gap)}>\n${inner(node.children, false)}\n${pad}</div>`;
      case "scroll": {
        const flow = windowOf(node.children);
        return `${pad}<div class="sky-scroll"${flow ? ` s-scroll="${flow}"` : ""}${this.look(node.look)}>\n${inner(node.children)}\n${pad}</div>`;
      }
      case "table":
        return `${pad}<table class="sky-table"${this.look(node.look)}>\n${inner(node.children, true)}\n${pad}</table>`;
      case "cell":
        return inTable ? `${pad}<td${this.look(node.look)}>\n${inner(node.children, false)}\n${pad}</td>` : `${pad}<div${this.look(node.look)}>\n${inner(node.children, false)}\n${pad}</div>`;
      case "layer": {
        // A layer is a dialog: shown over the page with the focus, and Escape closes it, as it did, by the local
        // that shows it, or by going back.
        const close = this.shownBy ? `${this.shownBy} = false` : "back";
        return `${pad}<dialog class="sky-layer" aria-modal="true" @cancel="${close}"${this.look(node.look)}>\n${inner(node.children)}\n${pad}</dialog>`;
      }
      case "form": {
        // Enter in an input of the form presses its first button that calls, which is the form's submit.
        const first = firstCall(node.children);
        const submit = first ? ` @submit=${q(this.action(first.action))}` : "";
        if (first) submitting.add(first);
        return `${pad}<form class="sky-form" role="form" s-form${submit}${this.look(node.look)}>\n${inner(node.children)}\n${pad}</form>`;
      }
      case "text":
        return `${pad}<p${this.look(node.look)}>${this.parts(node.parts)}</p>`;
      case "button": {
        const label = this.parts(node.parts);
        if (submitting.has(node)) return `${pad}<button type="submit"${this.look(node.look)}>${label}</button>`;
        return `${pad}<button type="button" @click=${q(this.action(node.action))}${this.look(node.look)}>${label}</button>`;
      }
      case "if": {
        const cond = this.expr(node.cond);
        const outer = this.shownBy;
        this.shownBy = node.cond.k === "name" ? node.cond.n : null;
        const then = `${pad}<div class="sky-contents" s-if=${q(cond)}>\n${inner(node.then)}\n${pad}</div>`;
        this.shownBy = outer;
        return node.else.length ? `${then}\n${pad}<div class="sky-contents" s-else>\n${inner(node.else)}\n${pad}</div>` : then;
      }
      case "for": {
        const source = node.source ? this.expr(node.source) : `${node.flow}${node.args.length ? `(${node.args.map((arg) => this.expr(arg)).join(", ")})` : ""}`;
        if (!node.source) this.uses(node.flow);
        const head = `${node.item} in ${source}${node.key ? ` key ${this.expr(node.key)}` : ""}`;
        return inTable ? `${pad}<tbody s-for=${q(head)}>\n${inner(node.children, true)}\n${pad}</tbody>` : `${pad}<div class="sky-contents" s-for=${q(head)}>\n${inner(node.children)}\n${pad}</div>`;
      }
      case "component":
        return `${pad}${this.component(node)}`;
      case "input":
        return this.input(node, pad);
      default:
        // A view's element and the nodes the compiler makes are not written with nodes.
        return "";
    }
  }

  private component(node: OldUi & { k: "component" }): string {
    const tag = this.screenTag(node.name);
    const used = this.components.get(node.name.includes(".") ? node.name : qualified(this.unit.path, node.name))?.item;
    const attrs: string[] = [];
    node.args.forEach((arg, index) => {
      const name = arg.name || used?.params[index]?.name || `arg${index}`;
      if (arg.action) attrs.push(` @${name.replace(/^on_/, "")}=${q(this.action(arg.action))}`);
      else if (arg.expr) attrs.push(` :${name}=${q(this.expr(arg.expr))}`);
    });
    return `<${tag}${attrs.join("")}${this.look(node.look)} />`;
  }

  private input(node: OldUi & { k: "input" }, pad: string): string {
    // The call is sent with Enter, or as it is typed after the pause of `live`; with a check, only when what is typed
    // passes it.
    const live = node.liveMs > 0 ? ` s-live="${node.liveMs}.ms"` : "";
    // A check takes the text that was typed, or nothing.
    const checked = node.check ? `${node.check}(${this.takesText(node.check) ? node.name : ""})` : "";
    const guard = node.check ? ` when ${checked}` : "";
    const call = node.call ? ` @${node.liveMs > 0 ? "input" : "enter"}=${q(this.action({ k: "call", name: node.call.name, args: node.call.args, span: node.span }) + guard)}` : "";
    if (node.else) this.note(node, `the input ${node.name} called ${node.else.name} when what is typed stops passing its check, which a view does not do`);
    const holder = node.placeholder ? ` placeholder="${escape(node.placeholder)}"` : "";
    const named = node.label ? "" : ` aria-label="${escape(node.name)}"`;
    // What is typed and refused by its check is said under the input, tied to it, and marks it.
    const refused = `${node.name} != "" and not ${checked}`;
    const marked = node.check ? ` :aria-invalid=${q(refused)} aria-describedby="hint-${node.name}"` : "";
    const input = `<input s-model="${node.name}"${holder}${named}${marked}${live}${call}${node.kind === "Int" ? ' inputmode="numeric"' : ""}${this.look(node.look)} />`;
    const hint = node.check
      ? `\n${pad}  <p class="sky-hint" id="hint-${node.name}" s-if=${q(refused)}>${escape(node.hint ?? "")}</p>`
      : node.kind === "Int"
        ? // An input of an Int that does not hold one is marked by the window, and its stylesheet shows the hint.
          `\n${pad}  <p class="sky-hint sky-invalid">${escape(node.hint ?? "a whole number")}</p>`
        : "";
    if (node.check) this.uses(node.check);
    // An input that calls is emptied when its call commits, as a form's inputs are.
    return `${pad}<label class="sky-field"${node.call ? " s-form" : ""}>${node.label ? `<span class="sky-label">${escape(node.label)}</span>` : ""}\n${pad}  ${input}${hint}\n${pad}</label>`;
  }

  private parts(parts: Array<{ k: "lit"; s: string } | { k: "expr"; e: SExpr }>): string {
    return parts.map((part) => (part.k === "lit" ? escape(part.s) : `{${this.expr(part.e)}}`)).join("");
  }
}

// The buttons that are their form's submit, found while the form is written.
const submitting = new WeakSet<OldUi>();

function firstCall(nodes: OldUi[]): (OldUi & { k: "button" }) | undefined {
  for (const node of nodes) {
    if (node.k === "button" && node.action.k === "call") return node;
    if (node.k === "component" || node.k === "form") continue;
    const inner = "children" in node ? node.children : node.k === "if" ? [...node.then, ...node.else] : [];
    const found = firstCall(inner);
    if (found) return found;
  }
  return undefined;
}

// Whether a node is written as one element, which a component's root may be.
function single(node: OldUi): boolean {
  return !["if", "for", "component"].includes(node.k) && !(node.k === "input");
}

function children(e: SExpr): SExpr[] {
  const out: SExpr[] = [];
  for (const value of Object.values(e)) {
    if (value && typeof value === "object" && "k" in value && "span" in value) out.push(value as SExpr);
    if (Array.isArray(value)) {
      for (const item of value) {
        if (item && typeof item === "object" && "k" in item && "span" in item) out.push(item as SExpr);
        if (item && typeof item === "object" && "value" in item && item.value && typeof item.value === "object" && "k" in item.value) out.push(item.value as SExpr);
        if (item && typeof item === "object" && "e" in item && item.e && typeof item.e === "object") out.push(item.e as SExpr);
      }
    }
  }
  return out;
}

// A text of the page: a character HTML reads as markup, and a brace a view reads as a hole, by its name.
function escape(text: string): string {
  return text.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/\{/g, "&lbrace;").replace(/\}/g, "&rbrace;");
}

// An expression as an attribute's value, with its quotes: between double quotes, or single ones when it holds a text,
// which Skelpy writes between double quotes.
function q(code: string): string {
  if (!code.includes('"')) return `"${code}"`;
  if (!code.includes("'")) return `'${code}'`;
  throw new Error(`${code} holds both kinds of quotes, and is not written in an attribute`);
}
