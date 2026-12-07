import { fail, type Span } from "../errors/errors.ts";
import type { Param, SExpr } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import type { Action, CallRef, Ui } from "../syntax/ui.ts";
import { childExprs } from "./walk.ts";

// The names the runtime binds before a program runs. A program can read them and cannot make them.
const RESERVED: Record<string, string> = {
  caller: "the identity of whoever is calling",
  operator: "the identity of the operator",
  clock: "the identity of the clock",
  now: "the time of the event an effect makes",
};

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
export function checkNames(items: Item[], outside = new Map<string, string>()) {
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
      ui(item.ui, here);
    }
    if (item.k === "screen") {
      bindParams(item.params, here, "parameter");
      stmts(item.locals, here);
      stmts(item.presence, here);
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
  for (const item of items) {
    if (item.k === "use" || item.k === "import" || item.k === "migrate" || item.k === "every" || item.k === "invariant") continue;
    if (item.k === "test") {
      const first = tests.get(item.name);
      if (first) fail(item.span, `a test named "${item.name}" is already on line ${first.line}`);
      tests.set(item.name, item.span);
      continue;
    }
    add(item.name, item.k === "shared" && item.replicaOf ? "replica" : item.k, item.span);
    if (item.k === "enum") for (const tag of item.tags) add(tag, "tag", item.span);
    if (item.k === "record") once(item.fields.map((f) => ({ name: f.name, span: item.span })), "field", ` of ${item.name}`);
    if (item.k === "view" || item.k === "message") once(item.fields.map((name) => ({ name, span: item.span })), "field", ` of ${item.name}`);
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
    if (global && !asks) fail(span, `${name} is already a ${global.kind}, and a ${what} of that name would hide it`, `use another name for the ${what}`);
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

function stmt1(s: Stmt, scope: Scope) {
  switch (s.k) {
    case "let":
      expr(s.expr, scope);
      scope.make(s.name, s.span, "variable");
      return;
    case "local":
      expr(s.expr, scope);
      scope.make(s.name, s.span, "local");
      return;
    case "presence":
      expr(s.expr, scope);
      scope.make(s.name, s.span, "presence");
      return;
    case "session":
      scope.make(s.name, s.span, "session");
      return;
    case "database":
      return;
    case "if":
      expr(s.cond, scope);
      stmts(s.then, scope.child());
      stmts(s.else, scope.child());
      return;
    case "at":
    case "gateCall":
    case "queueFull":
      stmts(s.body, scope.child());
      return;
    case "allow":
    case "expect":
    case "result":
    case "assign":
    case "write":
      expr(s.expr, scope);
      if (s.k === "write") for (const step of s.path.steps) if (step.k === "index") expr(step.i, scope);
      return;
    case "call":
    case "tell":
    case "stop":
      for (const arg of s.args) expr(arg, scope);
      return;
    case "after":
      for (const arg of s.args) expr(arg, scope);
      if (s.key) expr(s.key, scope);
      if (s.then) for (const arg of s.then.args) expr(arg, scope);
      if (s.compensate) for (const arg of s.compensate.args) expr(arg, scope);
      return;
    case "forget":
      expr(s.subject, scope);
      return;
    case "drop":
      for (const step of s.path.steps) if (step.k === "index") expr(step.i, scope);
      return;
    default:
      return;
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

function action(a: Action, scope: Scope) {
  if (a.k === "call" || a.k === "go") for (const arg of a.args) expr(arg, scope);
  if (a.k === "assign") expr(a.expr, scope);
}

function call(c: CallRef | null, scope: Scope) {
  if (c) for (const arg of c.args) expr(arg, scope);
}

function ui(nodes: Ui[], scope: Scope) {
  for (const node of nodes) {
    if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") {
      ui(node.children, scope);
    } else if (node.k === "text") {
      for (const part of node.parts) if (part.k === "expr") expr(part.e, scope);
    } else if (node.k === "button") {
      for (const part of node.parts) if (part.k === "expr") expr(part.e, scope);
      action(node.action, scope);
    } else if (node.k === "if") {
      expr(node.cond, scope);
      ui(node.then, scope.child());
      ui(node.else, scope.child());
    } else if (node.k === "for") {
      if (node.source) expr(node.source, scope);
      for (const arg of node.args) expr(arg, scope);
      const inner = scope.child();
      inner.make(node.item, node.span, "loop variable");
      if (node.key) expr(node.key, inner);
      ui(node.children, inner);
    } else if (node.k === "component") {
      for (const arg of node.args) {
        if (arg.expr) expr(arg.expr, scope);
        if (arg.action) action(arg.action, scope);
      }
    } else if (node.k === "input") {
      call(node.call, scope);
      call(node.else, scope);
    }
  }
}
