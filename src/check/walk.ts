import type { SExpr } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import type { Action, Ui } from "../syntax/ui.ts";

// The children of an expression, each replaced by what `fn` makes of it: the one place that knows where an
// expression holds others. A node whose children all come back the same is returned itself, so a walk that only
// reads makes nothing new; one that changes a child gets a new node, and the old one is left as it was.
export function mapChildExprs(e: SExpr, fn: (child: SExpr) => SExpr): SExpr {
  switch (e.k) {
    case "unop":
    case "field":
    case "is":
    case "currency": {
      const a = fn(e.a);
      return a === e.a ? e : { ...e, a };
    }
    case "binop": {
      const a = fn(e.a);
      const b = fn(e.b);
      return a === e.a && b === e.b ? e : { ...e, a, b };
    }
    case "index": {
      const a = fn(e.a);
      const i = fn(e.i);
      return a === e.a && i === e.i ? e : { ...e, a, i };
    }
    case "call": {
      const args = mapAll(e.args, fn);
      const place = e.in && fn(e.in);
      return args === e.args && place === e.in ? e : { ...e, args, ...(place ? { in: place } : {}) };
    }
    case "preview":
    case "phrase": {
      const args = mapAll(e.args, fn);
      return args === e.args ? e : { ...e, args };
    }
    case "method": {
      const recv = fn(e.recv);
      const args = mapAll(e.args, fn);
      const place = e.in && fn(e.in);
      return recv === e.recv && args === e.args && place === e.in ? e : { ...e, recv, args, ...(place ? { in: place } : {}) };
    }
    case "list": {
      const xs = mapAll(e.xs, fn);
      return xs === e.xs ? e : { ...e, xs };
    }
    case "some": {
      const value = fn(e.value);
      return value === e.value ? e : { ...e, value };
    }
    case "fold": {
      const list = fn(e.list);
      const init = fn(e.init);
      const body = fn(e.body);
      return list === e.list && init === e.init && body === e.body ? e : { ...e, list, init, body };
    }
    case "map": {
      const list = fn(e.list);
      const init = e.init ? fn(e.init) : undefined;
      const body = fn(e.body);
      const where = e.where ? fn(e.where) : undefined;
      return list === e.list && init === e.init && body === e.body && where === e.where ? e : { ...e, list, ...(init ? { init } : {}), body, ...(where ? { where } : {}) };
    }
    case "if": {
      const cond = fn(e.cond);
      const then = fn(e.then);
      const other = fn(e.else);
      return cond === e.cond && then === e.then && other === e.else ? e : { ...e, cond, then, else: other };
    }
    case "declassify": {
      const expr = fn(e.expr);
      return expr === e.expr ? e : { ...e, expr };
    }
    case "forgotten": {
      const subject = fn(e.subject);
      return subject === e.subject ? e : { ...e, subject };
    }
    case "related": {
      const who = fn(e.who);
      const row = fn(e.row);
      const rows = e.rows ? fn(e.rows) : undefined;
      return who === e.who && row === e.row && rows === e.rows ? e : { ...e, who, row, ...(rows ? { rows } : {}) };
    }
    case "record": {
      let changed = false;
      const fields = e.fields.map((item) => {
        const value = fn(item.value);
        if (value === item.value) return item;
        changed = true;
        return { ...item, value };
      });
      return changed ? { ...e, fields } : e;
    }
    case "interp": {
      let changed = false;
      const parts = e.parts.map((part) => {
        if (part.k !== "expr") return part;
        const next = fn(part.e);
        if (next === part.e) return part;
        changed = true;
        return { ...part, e: next };
      });
      return changed ? { ...e, parts } : e;
    }
    default:
      // A literal, a name, `none`, `pending`, and `refusal` hold no expression.
      return e;
  }
}

function mapAll(xs: SExpr[], fn: (child: SExpr) => SExpr): SExpr[] {
  let out: SExpr[] | null = null;
  for (let i = 0; i < xs.length; i++) {
    const next = fn(xs[i]!);
    if (next !== xs[i] && !out) out = xs.slice(0, i);
    if (out) out.push(next);
  }
  return out ?? xs;
}

export function childExprs(e: SExpr): SExpr[] {
  const out: SExpr[] = [];
  mapChildExprs(e, (child) => {
    out.push(child);
    return child;
  });
  return out;
}

// Each expression of an item, and everything inside each, as `walkStmts` and `walkUi` read a body and a screen.
export function walkItem(item: Item, fn: (e: SExpr) => void) {
  if (item.k === "shared") walkExpr(item.init, fn);
  if (item.k === "pure") walkExpr(item.body, fn);
  if (item.k === "view" && item.allow) walkExpr(item.allow, fn);
  if (item.k === "message" && item.allow) walkExpr(item.allow, fn);
  if (item.k === "flow" && item.where) walkExpr(item.where, fn);
  if (item.k === "migrate") walkExpr(item.body, fn);
  if (item.k === "invariant") walkExpr(item.expr, fn);
  if (item.k === "effect") {
    for (const read of item.reads) if (read.key) walkExpr(read.key, fn);
    walkStmts(item.body, fn);
  }
  if (item.k === "test") walkStmts(item.body, fn);
  if (item.k === "screen") {
    if (item.allow) walkExpr(item.allow, fn);
    walkStmts([...item.locals, ...item.presence, ...(item.own ?? [])], fn);
    walkUi(item.ui, fn);
  }
  if (item.k === "component" && item.own) walkStmts(item.own, fn);
}

// The parts of a condition joined by `and`, each on its own: `a and b and c` is `a`, `b`, and `c`.
export function conjuncts(expr: SExpr): SExpr[] {
  return expr.k === "binop" && expr.op === "and" ? [...conjuncts(expr.a), ...conjuncts(expr.b)] : [expr];
}

export function walkExpr(e: SExpr, fn: (e: SExpr) => void) {
  fn(e);
  mapChildExprs(e, (child) => {
    walkExpr(child, fn);
    return child;
  });
}

export function idents(e: SExpr, out = new Set<string>()): Set<string> {
  walkExpr(e, (node) => {
    if (node.k === "name") out.add(node.n);
  });
  return out;
}

export function freeNames(expr: SExpr, bound = new Set<string>()): string[] {
  if (expr.k === "name") return bound.has(expr.n) ? [] : [expr.n];
  if (expr.k === "fold") {
    const inner = new Set(bound);
    inner.add(expr.acc);
    inner.add(expr.item);
    return [...freeNames(expr.list, bound), ...freeNames(expr.init, bound), ...freeNames(expr.body, inner)];
  }
  if (expr.k === "map") {
    const inner = new Set(bound);
    inner.add(expr.item);
    return [...freeNames(expr.list, bound), ...(expr.init ? freeNames(expr.init, bound) : []), ...freeNames(expr.body, inner), ...(expr.where ? freeNames(expr.where, inner) : [])];
  }
  return childExprs(expr).flatMap((child) => freeNames(child, bound));
}

export function mentionsField(expr: SExpr, pred: (field: SExpr & { k: "field" }) => boolean): boolean {
  if (expr.k === "field" && pred(expr)) return true;
  return childExprs(expr).some((child) => mentionsField(child, pred));
}

// Each expression a statement holds, replaced in place by what `fn` makes of it: the one place that knows where a
// statement holds expressions. An `if`'s condition is one; its branches are blocks (`innerBlocks`). A list that
// comes back the same is kept, so a walk that only reads changes nothing.
export function mapStmtExprs(stmt: Stmt, fn: (e: SExpr) => SExpr) {
  switch (stmt.k) {
    case "allow":
    case "let":
    case "expect":
    case "assign":
    case "local":
    case "presence":
    case "own":
    case "derived":
    case "result":
      stmt.expr = fn(stmt.expr);
      return;
    case "if":
      stmt.cond = fn(stmt.cond);
      return;
    case "for":
      stmt.list = fn(stmt.list);
      return;
    case "forget":
      stmt.subject = fn(stmt.subject);
      return;
    case "reject":
      stmt.text = fn(stmt.text);
      return;
    case "write":
    case "drop":
      for (const step of stmt.path.steps) if (step.k === "index") step.i = fn(step.i);
      if (stmt.k === "write") stmt.expr = fn(stmt.expr);
      return;
    case "call":
      stmt.args = mapAll(stmt.args, fn);
      if (stmt.in) stmt.in = fn(stmt.in);
      return;
    case "tell":
      stmt.args = mapAll(stmt.args, fn);
      if (stmt.in) stmt.in = fn(stmt.in);
      return;
    case "stop":
      stmt.args = mapAll(stmt.args, fn);
      return;
    case "after":
      stmt.args = mapAll(stmt.args, fn);
      if (stmt.in) stmt.in = fn(stmt.in);
      if (stmt.key) stmt.key = fn(stmt.key);
      if (stmt.then) stmt.then.args = mapAll(stmt.then.args, fn);
      if (stmt.compensate) stmt.compensate.args = mapAll(stmt.compensate.args, fn);
      return;
    default:
      return;
  }
}

// Each expression a node of a screen holds, replaced in place, as `mapStmtExprs` does for a statement. The nodes it
// holds are its children (`innerUis`).
export function mapUiExprs(node: Ui, fn: (e: SExpr) => SExpr) {
  switch (node.k) {
    case "text":
      for (const part of node.parts) if (part.k === "expr") part.e = fn(part.e);
      return;
    case "if":
      node.cond = fn(node.cond);
      return;
    case "for":
      if (node.source) node.source = fn(node.source);
      node.args = mapAll(node.args, fn);
      if (node.key) node.key = fn(node.key);
      return;
    case "component":
      for (const arg of node.args) {
        if (arg.expr) arg.expr = fn(arg.expr);
        if (arg.action) mapActionExprs(arg.action, fn);
      }
      for (const attr of node.attrs ?? []) for (const part of attr.parts) if (part.k === "expr") part.e = fn(part.e);
      return;
    case "el":
      for (const attr of node.attrs) for (const part of attr.parts) if (part.k === "expr") part.e = fn(part.e);
      for (const on of node.on) {
        mapActionExprs(on.action, fn);
        if (on.when) on.when = fn(on.when);
      }
      return;
    case "given":
      for (const prop of node.props) prop.expr = fn(prop.expr);
      for (const own of node.owns) own.expr = fn(own.expr);
      return;
    case "widget":
      for (const prop of node.props) prop.expr = fn(prop.expr);
      for (const on of node.on) mapActionExprs(on.action, fn);
      for (const attr of node.attrs) for (const part of attr.parts) if (part.k === "expr") part.e = fn(part.e);
      return;
    default:
      return;
  }
}

// The actions a node of a screen runs: an element's events, and a widget's, which run as an element's do.
export function uiActions(node: Ui): Action[] {
  if (node.k === "el" || node.k === "widget") return node.on.map((on) => on.action);
  return [];
}

export function mapActionExprs(action: Action, fn: (e: SExpr) => SExpr) {
  if (action.k === "call" || action.k === "go") action.args = mapAll(action.args, fn);
  if (action.k === "go" && action.in) action.in = fn(action.in);
  if (action.k === "assign") action.expr = fn(action.expr);
}

// The nodes a node of a screen holds: a `for`'s, an element's, a slot's, and a component's put in its place, the two
// branches of an `if`, and what a component is given for its slots.
export function innerUis(node: Ui): Ui[][] {
  if (node.k === "for" || node.k === "el" || node.k === "slot" || node.k === "given") return [node.children];
  if (node.k === "if") return [node.then, node.else];
  if (node.k === "component") return (node.slots ?? []).map((slot) => slot.children);
  return [];
}

// Each node of a screen and every node inside it, each before the nodes it holds.
export function eachUi(ui: Ui[], fn: (node: Ui) => void) {
  for (const node of ui) {
    fn(node);
    for (const inner of innerUis(node)) eachUi(inner, fn);
  }
}

// The blocks a statement holds: the two branches of an `if`, and the body of a `for`, of `at`, of a gate's call,
// and of `queue ... full`. The one place that knows which statements hold others.
export function innerBlocks(stmt: Stmt): Stmt[][] {
  if (stmt.k === "if") return [stmt.then, stmt.else];
  if (stmt.k === "for" || stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") return [stmt.body];
  return [];
}

// Each statement of a body and of every block inside it, each before the blocks it holds.
export function eachStmt(body: Stmt[], fn: (stmt: Stmt) => void) {
  for (const stmt of body) {
    fn(stmt);
    for (const block of innerBlocks(stmt)) eachStmt(block, fn);
  }
}

// Whether a statement of a body, or of a block inside it, is one of which `pred` holds.
export function anyStmt(body: Stmt[], pred: (stmt: Stmt) => boolean): boolean {
  return body.some((stmt) => pred(stmt) || innerBlocks(stmt).some((block) => anyStmt(block, pred)));
}

// A reader of expressions, as the mappers above take one: it sees each expression, and everything inside it, and
// keeps it as it is.
function reading(fn: (e: SExpr) => void): (e: SExpr) => SExpr {
  return (e) => {
    walkExpr(e, fn);
    return e;
  };
}

// Each expression of the statements of a body and of the blocks inside them, and everything inside those.
export function walkStmts(stmts: Stmt[], fn: (e: SExpr) => void) {
  const read = reading(fn);
  eachStmt(stmts, (stmt) => mapStmtExprs(stmt, read));
}

// Each expression of the nodes of a screen and of the nodes inside them, and everything inside those.
export function walkUi(ui: Ui[], fn: (e: SExpr) => void) {
  const read = reading(fn);
  eachUi(ui, (node) => mapUiExprs(node, read));
}

