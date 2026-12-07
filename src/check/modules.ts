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

// A file of the program. `path` is its module name, `orders` or `billing.invoices`, and "" for the entry.
// `file` is where it is read from, for what is said about it: `orders.sky`, or `packages/shop/lib.sky` for a package's.
// `internal` is a module of a package that only the package's own files import.
export type Unit = { path: string; items: Item[]; file?: string; internal?: boolean };

// What a name of a file stands for: a declaration of some module.
// A tag says the enum it is of, `of`.
type Decl = { module: string; name: string; kind: string; exported: boolean; tag?: boolean; of?: string };

type ImportItem = Item & { k: "import" };

const STORED_FREE = new Set(["test", "migrate", "every", "use", "import", "invariant"]);

export function canonical(module: string, name: string): string {
  return module ? `${module}.${name}` : name;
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
    own.set(item.name, { module: unit.path, name: item.name, kind: item.k, exported });
    if (item.k === "enum") for (const tag of item.tags) own.set(tag, { module: unit.path, name: tag, kind: "tag", exported, tag: true, of: item.name });
  }
  return own;
}

export function linkModules(units: Unit[]): Item[] {
  files.clear();
  for (const unit of units) if (unit.file) files.set(unit.path, unit.file);
  const errors: CompileError[] = [];
  const err = (span: Span, reason: string, help?: string, replace?: Replace[]) => errors.push(new CompileError(reason, span, help, replace));
  const owns = new Map<string, Map<string, Decl>>();
  const exports = new Map<string, Map<string, Decl>>();
  for (const unit of units) owns.set(unit.path, declared(unit));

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
    for (const from of imports) {
      const theirs = exports.get(from.module);
      if (!theirs) continue;
      if (from.names) {
        for (const wanted of from.names) {
          const decl = theirs.get(wanted.name);
          if (!decl) {
            const hidden = owns.get(from.module)?.has(wanted.name);
            const near = hidden ? {} : slip(from.span, wanted.name, theirs.keys());
            err(from.span, hidden ? `${wanted.name} is private to ${fileOf(from.module)}` : `${from.module} has no ${wanted.name}`, hidden ? `export it from ${fileOf(from.module)}` : near.help, near.replace);
            continue;
          }
          bring(wanted.as, decl, from);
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
    try {
      checkNames(unit.items.filter((item) => item.k !== "import"), outside);
    } catch (caught) {
      if (caught instanceof CompileErrors) errors.push(...caught.all);
      else if (caught instanceof CompileError) errors.push(caught);
      else throw caught;
    }

    const usedFrom = new Set<string>();
    const usedAlias = new Set<string>();
    const resolver = new Resolver(unit.path, names, aliases, exports, owns, origin, usedFrom, usedAlias, err, tagOf);
    // The entry's declarations come first, so its first screen is the one a window opens on.
    const resolved = unit.items.filter((item) => item.k !== "import").map((item) => resolver.item(item));
    if (unit.path === "") out.unshift(...resolved);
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
        const decl = names.get(wanted.as);
        if (decl) mine.set(wanted.as, decl);
      }
    }
    exports.set(unit.path, mine);

    // An import that nothing in the file uses says something false about the file.
    for (const from of imports) {
      // `use shop.ui {}` takes a package for its style alone.
      if (from.names && from.names.length === 0 && from.use) continue;
      if (from.names) {
        const unused = from.names.filter((wanted) => !usedFrom.has(wanted.as)).map((wanted) => wanted.as);
        const word = from.use ? "use" : "import";
        if (unused.length === from.names.length) err(from.span, `nothing in this file uses what it ${from.use ? "takes" : "imports"} from ${from.module}`, `remove the ${word}`, from.exported ? undefined : [{ span: from.span, line: true }]);
        else if (unused.length > 0) err(from.span, `nothing in this file uses ${unused.join(", ")} from ${from.module}`, `remove ${unused.length === 1 ? "it" : "them"} from the ${word}`);
      } else {
        const alias = from.as ?? from.module.split(".").at(-1)!;
        if (!usedAlias.has(alias)) err(from.span, `nothing in this file uses ${alias}`, `remove the ${from.use ? "use" : "import"}`, from.exported ? undefined : [{ span: from.span, line: true }]);
      }
    }
  }
  if (errors.length > 0) throw errors.length === 1 ? errors[0]! : new CompileErrors(errors);
  return out;
}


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

  private declOf(name: string): Decl | undefined {
    return this.names.get(name);
  }

  // `orders.place`: a name of a module this file imports.
  private through(alias: string, member: string, span: Span): string | null {
    const target = this.aliases.get(alias);
    if (!target || this.names.has(alias)) return null;
    this.usedAlias.add(alias);
    const decl = this.exports.get(target.path)?.get(member);
    if (!decl) {
      const hidden = this.owns.get(target.path)?.has(member);
      if (hidden) this.err(span, `${member} is private to ${fileOf(target.path)}`, `export it from ${fileOf(target.path)}`);
      else {
        // A slip of the keys in the member: `orders.plce` for `orders.place`.
        const near = slip(span, member, this.exports.get(target.path)?.keys() ?? []);
        this.err(span, `${target.path} has no ${member}`, near.help, near.replace);
      }
      return member;
    }
    return full(decl);
  }

  // A name written where a declaration is named, which may be reached through a module: `place`, `orders.place`.
  private ref(name: string, span: Span): string {
    const dot = name.indexOf(".");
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
        for (const field of item.fields) this.type(field.type);
        return item;
      case "migrate":
        item.record = this.ref(item.record, item.span);
        item.body = this.expr(item.body);
        return item;
      case "view":
      case "message":
        item.name = canonical(this.module, item.name);
        item.of = this.ref(item.of, item.span);
        if (item.allow) item.allow = this.expr(item.allow);
        return item;
      case "pure":
        item.name = canonical(this.module, item.name);
        this.params(item.params);
        this.type(item.ret);
        item.body = this.expr(item.body);
        return item;
      case "effect":
        item.name = canonical(this.module, item.name);
        this.params(item.params);
        if (item.ret) this.type(item.ret);
        item.locks = item.locks.map((name) => this.ref(name, item.span));
        item.body = this.stmts(item.body);
        return item;
      case "screen":
        item.name = canonical(this.module, item.name);
        this.params(item.params);
        item.sees = item.sees.map((name) => this.ref(name, item.span));
        if (item.allow) item.allow = this.expr(item.allow);
        item.locals = this.stmts(item.locals);
        item.presence = this.stmts(item.presence);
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
        item.name = canonical(this.module, item.name);
        this.params(item.params);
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
        return item;
    }
  }

  private stmts(body: Stmt[]): Stmt[] {
    return body.map((stmt) => this.stmt(stmt));
  }

  private stmt(s: Stmt): Stmt {
    switch (s.k) {
      case "allow":
      case "let":
      case "expect":
      case "local":
      case "presence":
      case "result":
      case "assign":
        s.expr = this.expr(s.expr);
        return s;
      case "if":
        s.cond = this.expr(s.cond);
        s.then = this.stmts(s.then);
        s.else = this.stmts(s.else);
        return s;
      case "write":
      case "drop": {
        this.owned(s.path.root, s.path.span);
        s.path.root = this.plain(s.path.root);
        for (const step of s.path.steps) if (step.k === "index") step.i = this.expr(step.i);
        if (s.k === "write") s.expr = this.expr(s.expr);
        return s;
      }
      case "call": {
        const dot = s.name.indexOf(".");
        // `db.query(...)` on a line is a value, the result of the effect: only a module makes a dotted call.
        if (dot > 0 && !this.isModule(s.name.slice(0, dot))) {
          const parts = s.name.split(".");
          let recv: SExpr = { k: "name", n: parts[0]!, span: s.span };
          for (const part of parts.slice(1, -1)) recv = { k: "field", a: recv, name: part, span: s.span };
          return { k: "result", expr: this.expr({ k: "method", recv, name: parts.at(-1)!, args: s.args, span: s.span }), span: s.span };
        }
        s.args = s.args.map((arg) => this.expr(arg));
        s.name = this.ref(s.name, s.span);
        return s;
      }
      case "tell":
        s.args = s.args.map((arg) => this.expr(arg));
        if (s.op === "go") s.arg = this.ref(s.arg, s.span);
        return s;
      case "stop":
        s.name = this.ref(s.name, s.span);
        s.args = s.args.map((arg) => this.expr(arg));
        return s;
      case "after":
        // A write to a database names a parameter of the effect, which is named as the secret it asks for.
        if (s.exec) {
          s.exec.conn = this.plain(s.exec.conn);
          s.name = `${s.exec.conn}.exec`;
        } else s.name = this.ref(s.name, s.span);
        s.args = s.args.map((arg) => this.expr(arg));
        if (s.key) s.key = this.expr(s.key);
        if (s.then) {
          s.then.name = this.ref(s.then.name, s.span);
          s.then.args = s.then.args.map((arg) => this.expr(arg));
        }
        if (s.compensate) {
          s.compensate.name = this.ref(s.compensate.name, s.span);
          s.compensate.args = s.compensate.args.map((arg) => this.expr(arg));
        }
        return s;
      case "reject":
        s.text = this.expr(s.text);
        return s;
      case "forget":
        s.subject = this.expr(s.subject);
        return s;
      case "database":
        s.name = this.ref(s.name, s.span);
        return s;
      case "at":
        s.body = this.stmts(s.body);
        return s;
      case "gateCall":
        s.name = this.ref(s.name, s.span);
        s.body = this.stmts(s.body);
        return s;
      case "queueFull":
        s.body = this.stmts(s.body);
        return s;
      case "expectFailure":
        s.name = this.ref(s.name, s.span);
        return s;
      default:
        return s;
    }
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
    const decl = this.declOf(root);
    if (decl && decl.kind === "shared" && decl.module !== this.module) {
      this.note(root);
      this.err(span, `${root} belongs to ${fileOf(decl.module)}, and only its effects write it`, `call an effect that ${decl.module} exports`);
    }
  }

  // An expression, with each name resolved.
  private expr(e: SExpr): SExpr {
    switch (e.k) {
      case "name":
        e.n = this.plain(e.n);
        return e;
      case "call":
      case "preview":
        e.name = this.ref(e.name, e.span);
        e.args = e.args.map((arg) => this.expr(arg));
        return e;
      case "pending":
      case "refusal":
        e.name = this.ref(e.name, e.span);
        return e;
      case "record":
        e.name = this.ref(e.name, e.span);
        for (const field of e.fields) field.value = this.expr(field.value);
        return e;
      case "field": {
        // `orders.total` is the exported `total` of the module `orders`.
        if (e.a.k === "name" && this.isModule(e.a.n)) {
          const name = this.through(e.a.n, e.name, e.span) ?? e.name;
          return { k: "name", n: name, span: e.span };
        }
        e.a = this.expr(e.a);
        return e;
      }
      case "method": {
        const given = e.args;
        if (e.recv.k === "name" && this.isModule(e.recv.n)) {
          const name = this.through(e.recv.n, e.name, e.span) ?? e.name;
          return { k: "call", name, args: given.map((arg) => this.expr(arg)), ...(e.as !== undefined ? { as: e.as } : {}), span: e.span };
        }
        e.recv = this.expr(e.recv);
        e.args = given.map((arg) => this.expr(arg));
        if (e.kind) this.type(e.kind);
        return e;
      }
      case "unop":
        e.a = this.expr(e.a);
        return e;
      case "binop":
        e.a = this.expr(e.a);
        e.b = this.expr(e.b);
        return e;
      case "index":
        e.a = this.expr(e.a);
        e.i = this.expr(e.i);
        return e;
      case "list":
        e.xs = e.xs.map((x) => this.expr(x));
        return e;
      case "some":
        e.value = this.expr(e.value);
        return e;
      case "is":
        e.a = this.expr(e.a);
        if (e.pattern.k === "tag") e.pattern.name = this.ref(e.pattern.name, e.span);
        return e;
      case "fold":
        e.list = this.expr(e.list);
        e.init = this.expr(e.init);
        e.body = this.expr(e.body);
        return e;
      case "map":
        e.list = this.expr(e.list);
        if (e.init) e.init = this.expr(e.init);
        e.body = this.expr(e.body);
        return e;
      case "if":
        e.cond = this.expr(e.cond);
        e.then = this.expr(e.then);
        e.else = this.expr(e.else);
        return e;
      case "declassify":
        e.expr = this.expr(e.expr);
        return e;
      case "forgotten":
        e.subject = this.expr(e.subject);
        return e;
      case "currency":
        e.a = this.expr(e.a);
        return e;
      case "interp":
        for (const part of e.parts) if (part.k === "expr") part.e = this.expr(part.e);
        return e;
      default:
        return e;
    }
  }

  private action(a: Action): Action {
    if (a.k === "call" || a.k === "go") {
      a.name = this.ref(a.name, a.span);
      a.args = a.args.map((arg) => this.expr(arg));
    }
    if (a.k === "assign") a.expr = this.expr(a.expr);
    return a;
  }

  private uis(nodes: Ui[]): Ui[] {
    return nodes.map((node) => this.ui(node));
  }

  private ui(node: Ui): Ui {
    switch (node.k) {
      case "column":
      case "row":
      case "scroll":
      case "table":
      case "cell":
      case "layer":
      case "form":
        node.children = this.uis(node.children);
        return node;
      case "text":
        for (const part of node.parts) if (part.k === "expr") part.e = this.expr(part.e);
        return node;
      case "button":
        for (const part of node.parts) if (part.k === "expr") part.e = this.expr(part.e);
        node.action = this.action(node.action);
        return node;
      case "if":
        node.cond = this.expr(node.cond);
        node.then = this.uis(node.then);
        node.else = this.uis(node.else);
        return node;
      case "for":
        if (node.flow) node.flow = this.ref(node.flow, node.span);
        if (node.source) node.source = this.expr(node.source);
        node.args = node.args.map((arg) => this.expr(arg));
        if (node.key) node.key = this.expr(node.key);
        node.children = this.uis(node.children);
        return node;
      case "component":
        node.name = this.ref(node.name, node.span);
        for (const arg of node.args) {
          if (arg.expr) arg.expr = this.expr(arg.expr);
          if (arg.action) arg.action = this.action(arg.action);
        }
        return node;
      case "input":
        if (node.check) node.check = this.ref(node.check, node.span);
        for (const ref of [node.call, node.else]) {
          if (!ref) continue;
          ref.name = this.ref(ref.name, node.span);
          ref.args = ref.args.map((arg) => this.expr(arg));
        }
        return node;
      default:
        return node;
    }
  }
}
