import { fail, type Span } from "../errors/errors.ts";
import type { Param, SExpr } from "../syntax/expr.ts";
import type { Ui } from "../syntax/ui.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import { childExprs, innerBlocks, innerUis, mapStmtExprs, mapUiExprs } from "./walk.ts";

// The names the runtime binds before a program runs. A program can read them and cannot make them. `tenant` is one
// in a program that keeps organisations apart, and a name like any other in one that does not.
const BOUND: Record<string, string> = {
  caller: "the identity of whoever is calling",
  operator: "the identity of the operator",
  clock: "the identity of the clock",
  now: "the time of the event an effect makes",
};
const KEPT_APART: Record<string, string> = { ...BOUND, tenant: "the organisation a call runs in" };
let RESERVED = BOUND;

// `fold(xs, 0) { ... }` and its kin are forms of an expression, so a pure of one of these names would be read as the
// form. An effect, a component, or a value may still be named `count`.
// `first(rows) { ... }` and `last` are told from a pure of that name by their block; `min(a, b)` and `max` are not.
const FORMS = new Set(["fold", "map", "sum", "count", "min", "max"]);

type Declared = { kind: string; span: Span };

// Each name means one thing. A top-level name is declared once, whatever it names, and a name made
// inside an effect, a pure, a screen, a flow, a component, or a test does not take the place of
// another name that can be seen from there: not a declared one, not one made before it, and not
// one the language binds. So `caller` is always the caller, and `n <- n + 1` is always the shared `n`.
// `outside` holds the names a file sees from other files, by what they are, so a name made inside cannot take one.
export function checkNames(items: Item[], outside = new Map<string, string>(), tenant = false) {
  RESERVED = tenant ? KEPT_APART : BOUND;
  const globals = declare(items);
  for (const [name, kind] of outside) if (!globals.has(name)) globals.set(name, { kind, span: { line: 0, col: 0 } });
  for (const item of items) {
    const here = new Scope(globals);
    if (item.k === "pure") {
      bindParams(item.params, here, "parameter");
      expr(item.body, here);
    }
    if (item.k === "effect") {
      bindParams(item.params, here, "parameter");
      stmts(item.body, here);
    }
    if (item.k === "flow") {
      bindParams(item.params, here, "parameter");
      if (item.where) expr(item.where, here);
    }
    if (item.k === "component") {
      bindParams(item.params, here, "parameter");
      stmts(item.own ?? [], here);
      ui(item.ui, here);
    }
    if (item.k === "screen") {
      bindParams(item.params, here, "parameter");
      stmts(item.locals, here);
      stmts(item.presence, here);
      stmts(item.own ?? [], here);
      if (item.allow) expr(item.allow, here);
      ui(item.ui, here);
    }
    if (item.k === "test") stmts(item.body, here);
    if (item.k === "invariant") expr(item.expr, here);
    if (item.k === "view" || item.k === "message") {
      if (item.allow) expr(item.allow, here);
    }
    if (item.k === "gate") {
      for (const call of item.calls) once(call.params.map((p) => ({ name: p.name, span: p.span })), "parameter");
    }
  }
}

function declare(items: Item[]): Map<string, Declared> {
  const globals = new Map<string, Declared>();
  const add = (name: string, kind: string, span: Span) => {
    if (name in RESERVED) fail(span, `${name} is ${RESERVED[name]}, and a ${kind} cannot take its name`);
    if (FORMS.has(name) && kind === "pure") fail(span, `${name} is a form of the language, and a pure cannot take its name`, "choose another name");
    if ((name === "min" || name === "max") && kind === "effect") fail(span, `${name} is a form of the language, and an effect cannot take its name`, "choose another name");
    const first = globals.get(name);
    if (first) fail(span, `${name} is already declared as a ${first.kind}`, `the first one is on line ${first.span.line}`);
    globals.set(name, { kind, span });
  };
  const tests = new Map<string, Span>();
  // A purpose is read only after `for`, so its name is apart from the names of values.
  const purposes = new Map<string, Span>();
  for (const item of items) {
    if (item.k === "purpose") {
      const first = purposes.get(item.name);
      if (first) fail(item.span, `${item.name} is already declared as a purpose`, `the first one is on line ${first.line}`);
      purposes.set(item.name, item.span);
      continue;
    }
    if (item.k === "use" || item.k === "import" || item.k === "migrate" || item.k === "every" || item.k === "invariant" || item.k === "sheet" || item.k === "texts" || item.k === "tenant" || item.k === "retired") continue;
    if (item.k === "test") {
      const first = tests.get(item.name);
      if (first) fail(item.span, `a test named "${item.name}" is already on line ${first.line}`);
      tests.set(item.name, item.span);
      continue;
    }
    add(item.name, item.k === "shared" && item.replicaOf ? "replica" : item.k, item.span);
    if (item.k === "enum") for (const tag of item.tags) add(tag, "tag", item.span);
    if (item.k === "record") once(item.fields.map((f) => ({ name: f.name, span: item.span })), "field", ` of ${item.name}`);
    if (item.k === "view" || item.k === "message") {
      const shown = item.k === "view" ? [...item.fields, ...item.lookups.map((lookup) => lookup.name)] : item.fields;
      once(shown.map((name) => ({ name, span: item.span })), "field", ` of ${item.name}`);
    }
  }
  return globals;
}

// A list of names that must differ from each other.
function once(names: { name: string; span: Span }[], what: string, of = "") {
  const seen = new Set<string>();
  for (const { name, span } of names) {
    if (seen.has(name)) fail(span, `${name} is given twice as a ${what}${of}`);
    seen.add(name);
  }
}

class Scope {
  private readonly names = new Set<string>();
  constructor(private readonly globals: Map<string, Declared>, private readonly outer?: Scope) {}

  child(): Scope {
    return new Scope(this.globals, this);
  }

  has(name: string): boolean {
    return this.names.has(name) || (this.outer?.has(name) ?? false);
  }

  // The name of a thing made here: a parameter, a `let`, a loop variable, a name a pattern holds.
  declaredAs(name: string): string | undefined {
    return this.globals.get(name)?.kind;
  }

  make(name: string, span: Span, what: string, remember = true, asks = false) {
    if (name in RESERVED) fail(span, `${name} is ${RESERVED[name]}, and a ${what} cannot take its name`, `use another name`);
    const global = this.globals.get(name);
    if (global && !asks) fail(span, `${name} is already ${article(global.kind)} ${global.kind}, and ${article(what)} ${what} of that name would hide it`, `use another name for the ${what}`);
    if (this.has(name)) fail(span, `${name} is already made here, and a ${what} of that name would hide it`, `use another name for the ${what}`);
    if (remember) this.names.add(name);
  }
}

function bindParams(params: Param[], scope: Scope, what: string) {
  for (const param of params) {
    // `db: secret` is how an effect asks for the secret `db`, so it names a declared secret on purpose.
    scope.make(param.name, param.span, what, true, param.secret === true && scope.declaredAs(param.name) === "secret");
  }
}

function stmts(body: Stmt[], scope: Scope) {
  for (const stmt of body) stmt1(stmt, scope);
}

// What a statement makes is made after its expressions are read, and each block it holds is a scope of its own.
const MADE: Partial<Record<Stmt["k"], string>> = { let: "variable", local: "local", presence: "presence", session: "session", own: "own value", derived: "derived value" };

function stmt1(s: Stmt, scope: Scope) {
  mapStmtExprs(s, (e) => {
    expr(e, scope);
    return e;
  });
  const what = MADE[s.k];
  if (what && "name" in s) scope.make(s.name, s.span, what);
  for (const block of innerBlocks(s)) {
    const inner = scope.child();
    // A `for` makes its row for its body.
    if (s.k === "for") inner.make(s.item, s.span, "loop variable");
    stmts(block, inner);
  }
}

function expr(e: SExpr, scope: Scope) {
  if (e.k === "fold") {
    expr(e.list, scope);
    expr(e.init, scope);
    const inner = scope.child();
    inner.make(e.acc, e.span, "fold variable");
    inner.make(e.item, e.span, "fold variable");
    expr(e.body, inner);
    return;
  }
  if (e.k === "map") {
    expr(e.list, scope);
    if (e.init) expr(e.init, scope);
    const inner = scope.child();
    inner.make(e.item, e.span, "map variable");
    expr(e.body, inner);
    return;
  }
  if (e.k === "is") {
    expr(e.a, scope);
    // What a pattern names lasts for the rest of the `and` or the block it guards, so it is checked
    // against what can be seen and is not kept: two tests in a row may name the same thing.
    if (e.pattern.k === "some") scope.make(e.pattern.name, e.span, "name", false);
    return;
  }
  for (const child of childExprs(e)) expr(child, scope);
}

// A `for` makes its row for its key and its children; each branch of an `if` is a scope of its own.
function ui(nodes: Ui[], scope: Scope) {
  for (const node of nodes) {
    const row = node.k === "for" ? scope.child() : scope;
    if (node.k === "for") row.make(node.item, node.span, "loop variable");
    const key = node.k === "for" ? node.key : null;
    mapUiExprs(node, (e) => {
      expr(e, e === key ? row : scope);
      return e;
    });
    if (node.k === "if") {
      ui(node.then, scope.child());
      ui(node.else, scope.child());
    } else for (const inner of innerUis(node)) ui(inner, row);
  }
}

function article(word: string): string {
  return /^[aeiou]/.test(word) ? "an" : "a";
}
