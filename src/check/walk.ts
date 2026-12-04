import type { SExpr } from "../expr.ts";
import type { Item, Stmt } from "../parser.ts";
import type { Ui } from "../ui.ts";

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
      return [e.list, e.body];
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
  if (item.k === "effect") walkStmts(item.body, fn);
  if (item.k === "test") walkStmts(item.body, fn);
  if (item.k === "screen") {
    if (item.allow) fn(item.allow);
    walkStmts([...item.locals, ...item.presence], fn);
    walkUi(item.ui, fn);
  }
}

export function walkStmts(stmts: Stmt[], fn: (e: SExpr) => void) {
  for (const stmt of stmts) {
    if (stmt.k === "allow" || stmt.k === "let" || stmt.k === "expect" || stmt.k === "assign") fn(stmt.expr);
    if (stmt.k === "write") {
      fn(stmt.expr);
      for (const step of stmt.path.steps) if (step.k === "index") fn(step.i);
    }
    if (stmt.k === "call") for (const arg of stmt.args) fn(arg);
    if (stmt.k === "after") {
      for (const arg of stmt.args) fn(arg);
      if (stmt.key) fn(stmt.key);
      if (stmt.compensate) for (const arg of stmt.compensate.args) fn(arg);
    }
    if (stmt.k === "if") {
      fn(stmt.cond);
      walkStmts(stmt.then, fn);
      walkStmts(stmt.else, fn);
    }
    if (stmt.k === "queueFull") walkStmts(stmt.body, fn);
  }
}

export function idents(e: SExpr, out = new Set<string>()): Set<string> {
  switch (e.k) {
    case "name":
      out.add(e.n);
      break;
    case "unop":
      idents(e.a, out);
      break;
    case "binop":
      idents(e.a, out);
      idents(e.b, out);
      break;
    case "call":
    case "preview":
      for (const a of e.args) idents(a, out);
      break;
    case "field":
      idents(e.a, out);
      break;
    case "index":
      idents(e.a, out);
      idents(e.i, out);
      break;
    case "method":
      idents(e.recv, out);
      for (const a of e.args) idents(a, out);
      break;
    case "fold":
      idents(e.list, out);
      idents(e.init, out);
      idents(e.body, out);
      break;
    case "map":
      idents(e.list, out);
      idents(e.body, out);
      break;
    case "is":
      idents(e.a, out);
      break;
    case "some":
      idents(e.value, out);
      break;
    case "if":
      idents(e.cond, out);
      idents(e.then, out);
      idents(e.else, out);
      break;
    case "list":
      for (const item of e.xs) idents(item, out);
      break;
    case "record":
      for (const field of e.fields) idents(field.value, out);
      break;
    case "currency":
      idents(e.a, out);
      break;
    default:
      break;
  }
  return out;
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
  if (node.k === "button") walkAction(node.action, fn);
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

export function walkExpr(e: SExpr, fn: (e: SExpr) => void) {
  fn(e);
  if (e.k === "unop") walkExpr(e.a, fn);
  if (e.k === "binop") {
    walkExpr(e.a, fn);
    walkExpr(e.b, fn);
  }
  if (e.k === "call" || e.k === "preview") for (const a of e.args) walkExpr(a, fn);
  if (e.k === "field") walkExpr(e.a, fn);
  if (e.k === "index") {
    walkExpr(e.a, fn);
    walkExpr(e.i, fn);
  }
  if (e.k === "method") {
    walkExpr(e.recv, fn);
    for (const a of e.args) walkExpr(a, fn);
  }
  if (e.k === "fold") {
    walkExpr(e.list, fn);
    walkExpr(e.init, fn);
    walkExpr(e.body, fn);
  }
  if (e.k === "map") {
    walkExpr(e.list, fn);
    walkExpr(e.body, fn);
  }
  if (e.k === "is") walkExpr(e.a, fn);
  if (e.k === "some") walkExpr(e.value, fn);
  if (e.k === "list") for (const x of e.xs) walkExpr(x, fn);
}
