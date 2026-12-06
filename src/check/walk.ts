import type { SExpr } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import type { Ui } from "../syntax/ui.ts";

export function childExprs(e: SExpr): SExpr[] {
  switch (e.k) {
    case "unop":
      return [e.a];
    case "binop":
    case "fold":
      return e.k === "fold" ? [e.list, e.init, e.body] : [e.a, e.b];
    case "field":
      return [e.a];
    case "index":
      return [e.a, e.i];
    case "call":
    case "preview":
    case "method":
      return e.k === "method" ? [e.recv, ...e.args] : e.args;
    case "list":
      return e.xs;
    case "some":
      return [e.value];
    case "is":
      return [e.a];
    case "map":
      return e.init ? [e.list, e.init, e.body] : [e.list, e.body];
    case "record":
      return e.fields.map((field) => field.value);
    case "currency":
      return [e.a];
    case "if":
      return [e.cond, e.then, e.else];
    case "declassify":
      return [e.expr];
    case "pending":
      return [];
    case "forgotten":
      return [e.subject];
    case "interp":
      return e.parts.flatMap((part) => (part.k === "expr" ? [part.e] : []));
    default:
      return [];
  }
}

export function walkItem(item: Item, fn: (e: SExpr) => void) {
  if (item.k === "shared") fn(item.init);
  if (item.k === "pure") fn(item.body);
  if (item.k === "view" && item.allow) fn(item.allow);
  if (item.k === "message" && item.allow) fn(item.allow);
  if (item.k === "flow" && item.where) fn(item.where);
  if (item.k === "migrate") fn(item.body);
  if (item.k === "invariant") fn(item.expr);
  if (item.k === "effect") walkStmts(item.body, fn);
  if (item.k === "test") walkStmts(item.body, fn);
  if (item.k === "screen") {
    if (item.allow) fn(item.allow);
    walkStmts([...item.locals, ...item.presence], fn);
    walkUi(item.ui, fn);
  }
}

export function walkExpr(e: SExpr, fn: (e: SExpr) => void) {
  fn(e);
  for (const child of childExprs(e)) walkExpr(child, fn);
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
    return [...freeNames(expr.list, bound), ...(expr.init ? freeNames(expr.init, bound) : []), ...freeNames(expr.body, inner)];
  }
  return childExprs(expr).flatMap((child) => freeNames(child, bound));
}

export function mentionsField(expr: SExpr, pred: (field: SExpr & { k: "field" }) => boolean): boolean {
  if (expr.k === "field" && pred(expr)) return true;
  return childExprs(expr).some((child) => mentionsField(child, pred));
}

function pathIndexes(path: { steps: Array<{ k: string; i?: SExpr }> }): SExpr[] {
  const out: SExpr[] = [];
  for (const step of path.steps) if (step.k === "index" && step.i) out.push(step.i);
  return out;
}

export function walkStmtExprs(stmt: Stmt, fn: (e: SExpr) => void) {
  switch (stmt.k) {
    case "allow":
    case "let":
    case "expect":
    case "assign":
    case "local":
    case "presence":
    case "result":
      walkExpr(stmt.expr, fn);
      return;
    case "forget":
      walkExpr(stmt.subject, fn);
      return;
    case "reject":
      walkExpr(stmt.text, fn);
      return;
    case "write":
      walkExpr(stmt.expr, fn);
      for (const index of pathIndexes(stmt.path)) walkExpr(index, fn);
      return;
    case "drop":
      for (const index of pathIndexes(stmt.path)) walkExpr(index, fn);
      return;
    case "call":
    case "stop":
    case "tell":
      for (const arg of stmt.args) walkExpr(arg, fn);
      return;
    case "after":
      for (const arg of stmt.args) walkExpr(arg, fn);
      if (stmt.key) walkExpr(stmt.key, fn);
      if (stmt.then) for (const arg of stmt.then.args) walkExpr(arg, fn);
      if (stmt.compensate) for (const arg of stmt.compensate.args) walkExpr(arg, fn);
      return;
    default:
      return;
  }
}

export function walkStmts(stmts: Stmt[], fn: (e: SExpr) => void) {
  for (const stmt of stmts) {
    walkStmtExprs(stmt, fn);
    if (stmt.k === "if") {
      walkExpr(stmt.cond, fn);
      walkStmts(stmt.then, fn);
      walkStmts(stmt.else, fn);
    }
    if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") walkStmts(stmt.body, fn);
  }
}

export function walkUi(ui: Ui[], fn: (e: SExpr) => void) {
  for (const node of ui) walkOne(node, fn);
}

export function walkOne(node: Ui, fn: (e: SExpr) => void) {
  if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") walkUi(node.children, fn);
  if (node.k === "input") {
    for (const call of [node.call, node.else]) if (call) for (const arg of call.args) walkExpr(arg, fn);
  }
  if (node.k === "text") for (const p of node.parts) if (p.k === "expr") walkExpr(p.e, fn);
  if (node.k === "button") {
    for (const p of node.parts) if (p.k === "expr") walkExpr(p.e, fn);
    walkAction(node.action, fn);
  }
  if (node.k === "if") {
    walkExpr(node.cond, fn);
    walkUi(node.then, fn);
    walkUi(node.else, fn);
  }
  if (node.k === "for") {
    if (node.key) walkExpr(node.key, fn);
    if (node.source) walkExpr(node.source, fn);
    for (const arg of node.args) walkExpr(arg, fn);
    walkUi(node.children, fn);
  }
}

export function walkAction(a: { k: string; args?: SExpr[]; expr?: SExpr }, fn: (e: SExpr) => void) {
  if ("args" in a && a.args) for (const x of a.args) walkExpr(x, fn);
  if ("expr" in a && a.expr) walkExpr(a.expr, fn);
}

