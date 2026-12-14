// The files of a program, linked into one program. Each file is a module: its declarations are private unless it
// exports them, and another file reaches them through an import. Every name of every file is resolved here, once,
// to the name of its declaration in the whole program: the module's path, a dot, and its name (`orders.place`), or
// the name alone for the program's entry file. The passes after this one see only those names.
//
// See docs/design/modules.md.
import { CompileError, CompileErrors, type Replace, type Span } from "../errors/errors.ts";
import { slip } from "../errors/suggest.ts";
import type { Param, SExpr, SType } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import type { Action, Ui } from "../syntax/ui.ts";
import { checkNames } from "./names.ts";
import { innerBlocks, innerUis, mapChildExprs, mapStmtExprs, mapUiExprs } from "./walk.ts";

// A file of the program. `path` is its module name, `orders` or `billing.invoices`, and "" for the entry.
// `file` is where it is read from, for what is said about it: `orders.sky`, or `packages/shop/lib.sky` for a package's.
// `internal` is a module of a package that only the package's own files import.
// `view` is a `.skyview` file, whose screen or component is one name of the whole program (docs/design/views.md).
// A view of a package, `pkg`, gives a component named by its package, as the package's modules name what they give.
export type Unit = { path: string; items: Item[]; file?: string; internal?: boolean; view?: boolean; pkg?: string };

// What a name of a file stands for: a declaration of some module.
// A tag says the enum it is of, `of`.
// `span` is where the declaration is named, in its file.
type Decl = { module: string; name: string; kind: string; exported: boolean; tag?: boolean; of?: string; span?: Span };

type ImportItem = Item & { k: "import" };

const STORED_FREE = new Set(["test", "migrate", "every", "use", "import", "invariant", "sheet", "texts", "tenant"]);

export function canonical(module: string, name: string): string {
  return module ? `${module}.${name}` : name;
}

// A purpose is read only after `for`, so its name is apart from the names of values: `purpose notes` and `shared
// notes` are two names. Its key in a file's names is this.
function forKey(name: string): string {
  return `for ${name}`;
}

function full(decl: Decl): string {
  return canonical(decl.module, decl.name);
}

// The declarations a file makes, by the name it gives them. An enum's tags are values of the whole program, and
// keep their names.
function declared(unit: Unit): Map<string, Decl> {
  const own = new Map<string, Decl>();
  for (const item of unit.items) {
    if (STORED_FREE.has(item.k) || !("name" in item)) continue;
    const exported = "exported" in item && item.exported === true;
    // The screen or the component of a view is named as the program's entry names its own.
    const module = unit.view && (item.k === "screen" || item.k === "component") ? (unit.pkg ?? "") : unit.path;
    own.set(item.k === "purpose" ? forKey(item.name) : item.name, { module, name: item.name, kind: item.k, exported, span: item.span });
    if (item.k === "enum") for (const tag of item.tags) own.set(tag, { module: unit.path, name: tag, kind: "tag", exported, tag: true, of: item.name });
  }
  return own;
}

export function linkModules(units: Unit[]): Item[] {
  // A program that keeps organisations apart binds `tenant` in every file.
  const keptApart = units.some((unit) => unit.items.some((item) => item.k === "tenant"));
  files.clear();
  for (const unit of units) if (unit.file) files.set(unit.path, unit.file);
  const errors: CompileError[] = [];
  const err = (span: Span, reason: string, help?: string, replace?: Replace[]) => errors.push(new CompileError(reason, span, help, replace));
  const owns = new Map<string, Map<string, Decl>>();
  const exports = new Map<string, Map<string, Decl>>();
  for (const unit of units) owns.set(unit.path, declared(unit));
  // A view's screen or component is one name of the whole program, as the address of a screen is.
  const views = new Map<string, Decl>();
  const viewUnits = units.filter((unit) => unit.view);
  for (const unit of viewUnits) {
    const item = unit.items.find((item) => item.k === "screen" || item.k === "component")!;
    const decl = owns.get(unit.path)!.get(item.name)!;
    views.set(unit.path, decl);
    if (unit.pkg) continue;
    const twin = viewUnits.find((other) => other !== unit && !other.pkg && other.path.split(".").at(-1) === item.name);
    if (twin && twin.path < unit.path) err(item.span, `${item.name} is a view of ${files.get(twin.path)} too, and a screen or a component has one name in the program`, "rename one of the files");
    else if (owns.get("")?.has(item.name)) err(item.span, `${item.name} is a name of the program's entry too`, "rename the file, or the declaration");
  }
  const viewNames = new Map([...views].filter(([path]) => !viewUnits.find((unit) => unit.path === path)!.pkg).map(([path, decl]) => [decl.name, path]));
  const addresses = new Map(viewUnits.flatMap((unit) => unit.items.flatMap((item) => (item.k === "asset" && item.address ? [[canonical(unit.path, item.name), item.address] as const] : []))));
  const homes = viewUnits.flatMap((unit) => unit.items.filter((item): item is Item & { k: "screen" } => item.k === "screen" && item.home === true));
  for (const extra of homes.slice(1)) err(extra.span, `${homes[0]!.name} is the program's home already`, "say home of one screen");

  // The units come with what they import before them, so the exports of a module are known when a file that
  // imports it is read, re-exports included.
  const out: Item[] = [];
  for (const unit of units) {
    const own = owns.get(unit.path)!;
    const names = new Map<string, Decl>();
    const aliases = new Map<string, { path: string; span: Span }>();
    const origin = new Map<string, ImportItem | null>();
    // A tag brought with its enum: using the tag uses the name the enum was brought by.
    const tagOf = new Map<string, string>();
    const imports = unit.items.filter((item): item is ImportItem => item.k === "import");
    for (const [name, decl] of own) {
      names.set(name, decl);
      origin.set(name, null);
    }
    const bring = (local: string, decl: Decl, from: ImportItem) => {
      const there = names.get(local);
      if (there && full(there) !== full(decl)) {
        err(from.span, `${local} is already a name of this file`, `bring it under another name: { ${local} as another }`);
        return;
      }
      names.set(local, decl);
      origin.set(local, from);
      // An enum brings its tags with it. A tag that is already a name of the file is reached through its module.
      if (decl.kind === "enum") {
        const enumOwn = owns.get(decl.module)!;
        for (const [tag, tagDecl] of enumOwn) {
          if (!tagDecl.tag || tagDecl.of !== decl.name) continue;
          const there = names.get(tag);
          if (there && full(there) !== full(tagDecl)) {
            err(from.span, `the tag ${tag} of ${local} is already a name of this file`, `import ${decl.module} and write ${decl.module.split(".").at(-1)}.${tag}`);
            continue;
          }
          names.set(tag, tagDecl);
          origin.set(tag, from);
          tagOf.set(tag, local);
        }
      }
    };
    // A view sees the views of its folder without an import, as the files of one feature are written together.
    if (unit.view) {
      const folder = unit.path.split(".").slice(0, -1).join(".");
      for (const other of viewUnits) {
        const decl = views.get(other.path)!;
        if (other === unit || other.pkg !== unit.pkg || other.path.split(".").slice(0, -1).join(".") !== folder || names.has(decl.name)) continue;
        names.set(decl.name, decl);
        origin.set(decl.name, null);
      }
    }
    // The names an import asked for and did not get: each has its mistake already.
    const failed = new Set<string>();
    for (const from of imports) {
      const view = views.get(from.module);
      if (view) {
        // A view is imported by its file, and used by the name of the file or the one `as` gives.
        if (!unit.view) err(from.span, `${files.get(from.module)} is a view, and a module does not import one: the data does not depend on how it is shown`, "import the module from the view");
        else if (from.names) err(from.span, "a view is imported whole, and named by its file", `import ${from.module}`);
        else {
          from.names = [{ name: view.name, as: from.as ?? view.name }];
          delete from.as;
          bring(from.names[0]!.as, view, from);
        }
        continue;
      }
      const theirs = exports.get(from.module);
      if (!theirs) continue;
      if (from.names) {
        for (const wanted of from.names) {
          // A name brings what it names among the values, and the purpose of that name.
          const found = [theirs.get(wanted.name), theirs.get(forKey(wanted.name))].filter((decl): decl is Decl => decl !== undefined);
          if (!found.length) {
            const key = owns.get(from.module)?.has(wanted.name) ? wanted.name : forKey(wanted.name);
            const hidden = owns.get(from.module)?.has(key);
            const near = hidden ? {} : slip(from.span, wanted.name, theirs.keys());
            err(from.span, hidden ? `${wanted.name} is private to ${fileOf(from.module)}` : `${from.module === "" ? fileOf("") : from.module} has no ${wanted.name}`, hidden ? exportHelp(owns.get(from.module)!.get(key)!) : near.help, hidden ? exportEdit(owns.get(from.module)!.get(key)!) : near.replace);
            // It is not brought in, so the file's uses of it are not counted, and are not said to be none.
            failed.add(wanted.as);
            continue;
          }
          for (const decl of found) bring(decl.kind === "purpose" ? forKey(wanted.as) : wanted.as, decl, from);
        }
      } else {
        const alias = from.as ?? from.module.split(".").at(-1)!;
        if (names.has(alias) || aliases.has(alias)) err(from.span, `${alias} is already a name of this file`, `name the module: import ${from.module} as another`);
        else aliases.set(alias, { path: from.module, span: from.span });
      }
    }

    // A name made inside a declaration does not take the place of one this file can see.
    const outside = new Map<string, string>();
    for (const [name, decl] of names) if (!own.has(name)) outside.set(name, decl.kind);
    for (const alias of aliases.keys()) outside.set(alias, "module");
    // A view that reads texts reads them as `t`.
    const texts = unit.items.find((item): item is Item & { k: "texts" } => item.k === "texts");
    if (texts) outside.set("t", "texts");
    // And the state of its window as `offline`.
    if (unit.view) outside.set("offline", "state of the window");
    try {
      checkNames(unit.items.filter((item) => item.k !== "import"), outside, keptApart);
    } catch (caught) {
      if (caught instanceof CompileErrors) errors.push(...caught.all);
      else if (caught instanceof CompileError) errors.push(caught);
      else throw caught;
    }

    const usedFrom = new Set<string>();
    const usedAlias = new Set<string>();
    const resolver = new Resolver(unit.path, names, aliases, exports, owns, origin, usedFrom, usedAlias, err, tagOf, unit.view === true, viewNames, addresses, texts, unit.pkg);
    // The entry's declarations come first, so its first screen is the one a window opens on, unless a view says that
    // its screen is.
    const resolved = unit.items.filter((item) => item.k !== "import").map((item) => resolver.item(item));
    if (unit.path === "" || resolved.some((item) => item.k === "screen" && item.home)) out.unshift(...resolved);
    else out.push(...resolved);

    // What this module gives: what it exports, and what it brings in to give again.
    const mine = new Map<string, Decl>();
    for (const [name, decl] of own) if (decl.exported) mine.set(name, decl);
    for (const from of imports) {
      if (!from.exported) continue;
      if (!from.names) {
        err(from.span, "a module is given again name by name", `export import ${from.module} { ... }`);
        continue;
      }
      for (const wanted of from.names) {
        usedFrom.add(wanted.as);
        for (const key of [wanted.as, forKey(wanted.as)]) {
          const decl = names.get(key);
          if (decl) mine.set(key, decl);
        }
      }
    }
    exports.set(unit.path, mine);

    // An import that nothing in the file uses says something false about the file.
    for (const from of imports) {
      // `use shop.ui {}` takes a package for its style alone.
      if (from.names && from.names.length === 0 && from.use) continue;
      if (from.names) {
        const unused = from.names.filter((wanted) => !usedFrom.has(wanted.as) && !usedFrom.has(forKey(wanted.as)) && !failed.has(wanted.as)).map((wanted) => wanted.as);
        const word = from.use ? "use" : "import";
        // The program's file, which a view imports by its name, is named as the other messages name it.
        const source = from.module === "" ? fileOf("") : from.module;
        if (unused.length === from.names.length) err(from.span, `nothing in this file uses what it ${from.use ? "takes" : "imports"} from ${source}`, `remove the ${word}`, from.exported ? undefined : [{ span: from.span, line: true }]);
        else if (unused.length > 0) err(from.span, `nothing in this file uses ${unused.join(", ")} from ${source}`, `remove ${unused.length === 1 ? "it" : "them"} from the ${word}`);
      } else {
        const alias = from.as ?? from.module.split(".").at(-1)!;
        if (!usedAlias.has(alias)) err(from.span, `nothing in this file uses ${alias}`, `remove the ${from.use ? "use" : "import"}`, from.exported ? undefined : [{ span: from.span, line: true }]);
      }
    }
  }
  if (errors.length > 0) throw errors.length === 1 ? errors[0]! : new CompileErrors(errors);
  return out;
}

// How a private declaration is made one another file may read: `export` before it, written out.
function exportHelp(decl: Decl): string {
  const what = decl.tag ? `enum ${decl.of}` : `${decl.kind} ${decl.name}`;
  return `write export before it in ${fileOf(decl.module)}, export ${what}: another file reads only what a file exports`;
}

// The edit that exports a declaration: `export` before the word that starts it, on the line where it is named. A tag
// is exported with its enum, whose line is not known here, and is mended by hand.
function exportEdit(decl: Decl): Replace[] | undefined {
  if (decl.tag || !decl.span || !EXPORT_WORDS.has(decl.kind)) return undefined;
  return [{ span: { ...decl.span, col: 1 }, old: decl.kind, text: `export ${decl.kind}` }];
}

// The declarations whose kind is the word that starts them.
const EXPORT_WORDS = new Set(["effect", "pure", "record", "enum", "shared", "view", "message", "flow", "purpose", "component"]);

// The file of each module, where it is not the module's path: a package's.
const files = new Map<string, string>();

function fileOf(module: string): string {
  const known = files.get(module);
  if (known) return known;
  return module ? `${module.split(".").join("/")}.sky` : "the program's file";
}

class Resolver {
  constructor(
    private readonly module: string,
    private readonly names: Map<string, Decl>,
    private readonly aliases: Map<string, { path: string; span: Span }>,
    private readonly exports: Map<string, Map<string, Decl>>,
    private readonly owns: Map<string, Map<string, Decl>>,
    private readonly origin: Map<string, ImportItem | null>,
    private readonly usedFrom: Set<string>,
    private readonly usedAlias: Set<string>,
    private readonly err: (span: Span, reason: string, help?: string, replace?: Replace[]) => void,
    private readonly tagOf = new Map<string, string>(),
    private readonly view = false,
    // The name of each view of the program, and its path, which a file that uses it imports.
    private readonly viewNames = new Map<string, string>(),
    // The address of each file a view imports, by its name in the program.
    private readonly addresses = new Map<string, string>(),
    // The texts of each language the file reads as `t`, when it reads some.
    private readonly texts?: Item & { k: "texts" },
    // The package whose view this is, which names its component.
    private readonly pkg?: string,
  ) {}

  private note(local: string) {
    if (this.origin.get(local)) this.usedFrom.add(this.tagOf.get(local) ?? local);
  }

  // A name of this file, or the name as it is when it is not one: a local, a name the language binds, or a
  // mistake that a later pass reports.
  private plain(name: string): string {
    const decl = this.names.get(name);
    if (!decl) return name;
    this.note(name);
    return full(decl);
  }

  // `orders.place`: a name of a module this file imports.
  private through(alias: string, member: string, span: Span): string | null {
    const target = this.aliases.get(alias);
    if (!target || this.names.has(alias)) return null;
    this.usedAlias.add(alias);
    const decl = this.exports.get(target.path)?.get(member);
    if (!decl) {
      const hidden = this.owns.get(target.path)?.has(member);
      if (hidden) this.err(span, `${member} is private to ${fileOf(target.path)}`, exportHelp(this.owns.get(target.path)!.get(member)!));
      else {
        // A slip of the keys in the member: `orders.plce` for `orders.place`.
        const near = slip(span, member, this.exports.get(target.path)?.keys() ?? []);
        this.err(span, `${target.path === "" ? alias : target.path} has no ${member}`, near.help, near.replace);
      }
      return member;
    }
    return full(decl);
  }

  // A name written where a declaration is named, which may be reached through a module: `place`, `orders.place`.
  private ref(name: string, span: Span): string {
    const dot = name.indexOf(".");
    // A view is one name of the program, and a file sees it only by its import or in its folder.
    const view = this.viewNames.get(name);
    if (dot < 0 && view !== undefined && !this.names.has(name)) {
      this.err(span, `${name} is the view ${fileOf(view)}, which this file does not import`, this.view ? `import ${view}` : "a module does not import a view: the data does not depend on how it is shown");
      return name;
    }
    if (dot < 0) return this.plain(name);
    const alias = name.slice(0, dot);
    const member = name.slice(dot + 1);
    if (member.includes(".")) {
      this.err(span, `${name} names a module inside a name`, `import the module and use its last part: import ${name.slice(0, name.lastIndexOf("."))}`);
      return name;
    }
    const found = this.through(alias, member, span);
    if (found !== null) return found;
    this.err(span, `${alias} is not a module this file imports`, `import ${alias}`);
    return name;
  }

  // A purpose, by its name in this file or as `module.name`.
  private purposeRef(name: string, span: Span): string {
    const dot = name.indexOf(".");
    if (dot < 0) {
      const decl = this.names.get(forKey(name));
      if (!decl) return name;
      this.note(forKey(name));
      return full(decl);
    }
    const alias = name.slice(0, dot);
    const target = this.aliases.get(alias);
    const decl = target ? this.exports.get(target.path)?.get(forKey(name.slice(dot + 1))) : undefined;
    if (target) this.usedAlias.add(alias);
    if (!target || !decl) {
      this.err(span, target ? `${target.path} exports no purpose ${name.slice(dot + 1)}` : `${alias} is not a module this file imports`, target ? undefined : `import ${alias}`);
      return name;
    }
    this.usedAlias.add(alias);
    return full(decl);
  }

  private type(t: SType): SType {
    t.name = this.ref(t.name, t.span);
    if (t.arg) this.type(t.arg);
    return t;
  }

  private params(params: Param[]) {
    for (const param of params) {
      this.type(param.type);
      // `db: secret` names the secret it asks for.
      if (param.secret) param.name = this.plain(param.name);
    }
  }

  item(item: Item): Item {
    switch (item.k) {
      case "shared":
        item.name = canonical(this.module, item.name);
        if (item.type) this.type(item.type);
        item.init = this.expr(item.init);
        if (item.replicaOf) item.replicaOf = this.ref(item.replicaOf, item.span);
        return item;
      case "record":
        item.name = canonical(this.module, item.name);
        for (const field of item.fields) {
          this.type(field.type);
          if (field.purposes) field.purposes = field.purposes.map((name) => this.purposeRef(name, field.span ?? item.span));
        }
        return item;
      case "migrate":
        item.record = this.ref(item.record, item.span);
        item.body = this.expr(item.body);
        return item;
      case "view":
      case "message":
        item.name = canonical(this.module, item.name);
        item.of = this.ref(item.of, item.span);
        if (item.k === "view") for (const lookup of item.lookups) lookup.replica = this.ref(lookup.replica, lookup.span);
        if (item.k === "view") for (const owned of item.owned) if (owned.relation) owned.relation = this.plain(owned.relation);
        if (item.allow) item.allow = this.expr(item.allow);
        if (item.purposes) item.purposes = item.purposes.map((name) => this.purposeRef(name, item.span));
        return item;
      case "pure":
        item.name = canonical(this.module, item.name);
        if (item.purposes) item.purposes = item.purposes.map((name) => this.purposeRef(name, item.span));
        this.params(item.params);
        this.type(item.ret);
        item.body = this.expr(item.body);
        return item;
      case "effect":
        item.name = canonical(this.module, item.name);
        this.params(item.params);
        if (item.ret) this.type(item.ret);
        item.locks = item.locks.map((name) => this.ref(name, item.span));
        if (item.purposes) item.purposes = item.purposes.map((name) => this.purposeRef(name, item.span));
        for (const read of item.reads) {
          read.name = this.ref(read.name, read.span);
          if (read.key) read.key = this.expr(read.key);
        }
        item.body = this.stmts(item.body);
        return item;
      case "screen":
        item.name = canonical(this.view ? "" : this.module, item.name);
        this.params(item.params);
        item.sees = item.sees.map((name) => this.ref(name, item.span));
        if (item.allow) item.allow = this.expr(item.allow);
        item.locals = this.stmts(item.locals);
        item.presence = this.stmts(item.presence);
        if (item.own) item.own = this.stmts(item.own);
        item.ui = this.uis(item.ui);
        return item;
      case "flow":
        item.name = canonical(this.module, item.name);
        item.collection = this.ref(item.collection, item.span);
        this.params(item.params);
        item.view = this.ref(item.view, item.span);
        if (item.where) item.where = this.expr(item.where);
        return item;
      case "enum":
        item.name = canonical(this.module, item.name);
        item.tags = item.tags.map((tag) => canonical(this.module, tag));
        return item;
      case "test":
        item.body = this.stmts(item.body);
        return item;
      case "component":
        item.name = canonical(this.view ? (this.pkg ?? "") : this.module, item.name);
        this.params(item.params);
        if (item.own) item.own = this.stmts(item.own);
        item.ui = this.uis(item.ui);
        return item;
      case "invariant":
        item.expr = this.expr(item.expr);
        return item;
      case "every":
        item.name = this.ref(item.name, item.span);
        item.args = item.args.map((arg) => this.expr(arg));
        return item;
      case "secret":
        item.name = canonical(this.module, item.name);
        return item;
      case "gate":
        item.name = canonical(this.module, item.name);
        item.secret = this.ref(item.secret, item.span);
        for (const call of item.calls) {
          call.name = this.ref(call.name, item.span);
          for (const param of call.params) this.type(param.type);
        }
        return item;
      case "use":
      case "import":
      // A retired name is the log's, as `was` names it, and not a name of this file.
      case "retired":
      case "sheet":
      case "texts":
      case "old-screen":
      case "old-component":
        return item;
      case "asset":
      case "purpose":
        item.name = canonical(this.module, item.name);
        return item;
      case "tenant":
        item.record = this.ref(item.record, item.span);
        item.members = this.ref(item.members, item.span);
        return item;
      case "relation":
        item.name = canonical(this.module, item.name);
        item.record = this.ref(item.record, item.span);
        item.collection = this.ref(item.collection, item.span);
        return item;
      case "widget":
        item.name = canonical(this.module, item.name);
        for (const param of [...item.props, ...item.events.flatMap((event) => event.params)]) this.type(param.type);
        return item;
    }
  }

  private stmts(body: Stmt[]): Stmt[] {
    return body.map((stmt) => this.stmt(stmt));
  }

  // A statement, with each name resolved: the names it holds here, its expressions by `mapStmtExprs`, and its blocks.
  private stmt(s: Stmt): Stmt {
    switch (s.k) {
      case "write":
      case "drop":
        this.owned(s.path.root, s.path.span);
        s.path.root = this.plain(s.path.root);
        break;
      case "call": {
        const dot = s.name.indexOf(".");
        // `db.query(...)` on a line is a value, the result of the effect: only a module makes a dotted call.
        if (dot > 0 && !this.isModule(s.name.slice(0, dot))) {
          const parts = s.name.split(".");
          let recv: SExpr = { k: "name", n: parts[0]!, span: s.span };
          for (const part of parts.slice(1, -1)) recv = { k: "field", a: recv, name: part, span: s.span };
          return { k: "result", expr: this.expr({ k: "method", recv, name: parts.at(-1)!, args: s.args, span: s.span }), span: s.span };
        }
        s.name = this.ref(s.name, s.span);
        break;
      }
      case "tell":
        // A screen of a view is a name of the whole program, and an effect sends a window to it without an import:
        // the data names where a window goes, not how it is drawn.
        if (s.op === "go") s.arg = this.viewNames.has(s.arg) && !this.names.has(s.arg) ? s.arg : this.ref(s.arg, s.span);
        break;
      case "after":
        // A write to a database names a parameter of the effect, which is named as the secret it asks for.
        if (s.exec) {
          s.exec.conn = this.plain(s.exec.conn);
          s.name = `${s.exec.conn}.exec`;
        } else s.name = this.ref(s.name, s.span);
        if (s.then) s.then.name = this.ref(s.then.name, s.span);
        if (s.compensate) s.compensate.name = this.ref(s.compensate.name, s.span);
        break;
      case "stop":
      case "database":
      case "gateCall":
      case "expectFailure":
        s.name = this.ref(s.name, s.span);
        break;
    }
    mapStmtExprs(s, (e) => this.expr(e));
    for (const block of innerBlocks(s)) block.splice(0, block.length, ...this.stmts(block));
    return s;
  }

  private isModule(alias: string): boolean {
    return this.aliases.has(alias) && !this.names.has(alias);
  }

  // Only the effects of the module that declares a `shared` write it or drop its rows.
  private owned(root: string, span: Span) {
    if (this.isModule(root)) {
      this.usedAlias.add(root);
      this.err(span, `the state of ${fileOf(this.aliases.get(root)!.path)} is written only by its own effects`, `call an effect that ${this.aliases.get(root)!.path} exports`);
      return;
    }
    const decl = this.names.get(root);
    if (decl && decl.kind === "shared" && decl.module !== this.module) {
      this.note(root);
      this.err(span, `${root} belongs to ${fileOf(decl.module)}, and only its effects write it`, `call an effect that ${decl.module} exports`);
    }
  }

  // An expression, with each name resolved: the names it holds here, and its children by `mapChildExprs`.
  // `t.key(...)`: a text of the files `texts` names, with an argument for each of its holes.
  private phrase(key: string, args: SExpr[], span: Span): SExpr {
    const holes = this.texts!.holes?.get(key);
    if (!holes) {
      const near = slip(span, key, this.texts!.holes?.keys() ?? []);
      this.err(span, `${this.texts!.paths[0]} has no text ${key}`, near.help, near.replace);
    } else if (holes.length !== args.length) {
      this.err(span, `t.${key} has ${holes.length === 0 ? "no hole" : `the hole${holes.length === 1 ? "" : "s"} ${holes.map((hole) => `{${hole}}`).join(", ")}`}, and is given ${args.length}`, holes.length ? `t.${key}(${holes.join(", ")})` : `t.${key}`);
    }
    return { k: "phrase", set: this.texts!.set ?? "", key, args, span };
  }

  private expr(e: SExpr): SExpr {
    switch (e.k) {
      case "name": {
        // `offline` in a view is the state of its window, which no name of the view hides.
        if (e.n === "offline" && this.view && !this.names.has("offline")) return { k: "offline", span: e.span };
        // The name of a file a view imports is its address.
        const decl = this.names.get(e.n);
        if (decl?.kind === "asset") {
          this.note(e.n);
          return { k: "text", s: this.addresses.get(full(decl)) ?? "", span: e.span };
        }
        e.n = this.plain(e.n);
        return e;
      }
      case "call":
      case "preview":
      case "pending":
      case "refusal":
      case "record":
        e.name = this.ref(e.name, e.span);
        break;
      case "field":
        if (e.a.k === "name" && e.a.n === "t" && this.texts) return this.phrase(e.name, [], e.span);
        // `orders.total` is the exported `total` of the module `orders`.
        if (e.a.k === "name" && this.isModule(e.a.n)) return { k: "name", n: this.through(e.a.n, e.name, e.span) ?? e.name, span: e.span };
        break;
      case "method":
        if (e.recv.k === "name" && e.recv.n === "t" && this.texts) return this.phrase(e.name, e.args.map((arg) => this.expr(arg)), e.span);
        // `orders.place(3)` is a call of the exported effect `place` of the module `orders`.
        if (e.recv.k === "name" && this.isModule(e.recv.n)) {
          const name = this.through(e.recv.n, e.name, e.span) ?? e.name;
          return { k: "call", name, args: e.args.map((arg) => this.expr(arg)), ...(e.as !== undefined ? { as: e.as } : {}), ...(e.in ? { in: this.expr(e.in) } : {}), span: e.span };
        }
        if (e.kind) this.type(e.kind);
        if (e.purpose) e.purpose = { ...e.purpose, name: this.purposeRef(e.purpose.name, e.purpose.span) };
        break;
      case "is":
        if (e.pattern.k === "tag") e.pattern.name = this.ref(e.pattern.name, e.span);
        break;
      // `p.members` names a relation of this file, or of a module it imports by its last part, which the compiler
      // finds (check/relation.ts); a role is a tag.
      case "related":
        e.relation = this.plain(e.relation);
        if (e.roles) e.roles = e.roles.map((role) => this.ref(role, e.span));
        break;
    }
    return mapChildExprs(e, (child) => this.expr(child));
  }

  // A node of a screen, with each name resolved: the names it holds here, its expressions by `mapUiExprs`, and the
  // nodes it holds.
  private ui(node: Ui, loops: ReadonlySet<string> = new Set()): Ui {
    const action = (a: Action) => {
      if (a.k === "call" || a.k === "go") a.name = this.ref(a.name, a.span);
    };
    switch (node.k) {
      case "for": {
        // `for entry in row.entries`, with `row` the row of a `for` above, walks a field and not a flow of a module.
        const root = node.flow.split(".")[0]!;
        if (node.flow.includes(".") && loops.has(root)) {
          this.err(node.span, `${node.flow} is a field of a row, and a for in a screen walks a flow, or presence`, `keep each of them as a row of its own collection, and walk a flow of those rows`);
        } else if (node.flow) node.flow = this.ref(node.flow, node.span);
        break;
      }
      case "component":
        node.name = this.ref(node.name, node.span);
        for (const arg of node.args) if (arg.action) action(arg.action);
        break;
      case "el":
        for (const on of node.on) action(on.action);
        if (node.scroll) node.scroll = this.ref(node.scroll, node.span);
        break;
    }
    mapUiExprs(node, (e) => this.expr(e));
    const inside = node.k === "for" ? new Set([...loops, node.item]) : loops;
    for (const inner of innerUis(node)) inner.splice(0, inner.length, ...this.uis(inner, inside));
    return node;
  }

  private uis(nodes: Ui[], loops: ReadonlySet<string> = new Set()): Ui[] {
    return nodes.map((node) => this.ui(node, loops));
  }
}
