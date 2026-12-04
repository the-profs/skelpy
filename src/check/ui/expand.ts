import { fail, type Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Action, Ui } from "../../syntax/ui.ts";

type Subst = { exprs: Map<string, SExpr>; actions: Map<string, Action> };

export function expandUi(ui: Ui[], components: Map<string, Item & { k: "component" }>, depth: number): Ui[] {
  const out: Ui[] = [];
  for (const node of ui) {
    if (node.k === "component") {
      const component = components.get(node.name);
      if (!component) fail(node.span, `unknown component ${node.name}`);
      if (depth > 8) fail(node.span, "component nesting is too deep");
      const subst = bindComponent(component, node.args, node.span);
      out.push(...expandUi(component.ui.map((child) => substUi(child, subst)), components, depth + 1));
      continue;
    }
    if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") {
      out.push({ ...node, children: expandUi(node.children, components, depth) });
    } else if (node.k === "if") {
      out.push({
        ...node,
        then: expandUi(node.then, components, depth),
        else: expandUi(node.else, components, depth),
      });
    } else if (node.k === "for") out.push({ ...node, children: expandUi(node.children, components, depth) });
    else out.push(node);
  }
  return out;
}

function bindComponent(
  component: Item & { k: "component" },
  args: { name: string; expr?: SExpr; action?: Action }[],
  span: Span,
) {
  const exprs = new Map<string, SExpr>();
  const actions = new Map<string, Action>();
  const positional = args.filter((arg) => arg.name === "");
  component.params.forEach((param, index) => {
    const arg = args.find((item) => item.name === param.name) ?? positional[index];
    if (!arg) fail(span, `missing ${param.name}`);
    if (param.type.name === "Action") {
      if (!arg.action) fail(span, `${param.name} expects an action`);
      actions.set(param.name, arg.action);
      return;
    }
    if (arg.action) fail(span, `${param.name} is not an action`);
    if (!arg.expr) fail(span, `missing ${param.name}`);
    exprs.set(param.name, arg.expr);
  });
  return { exprs, actions };
}

function substUi(node: Ui, subst: Subst): Ui {
  if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") {
    return { ...node, children: node.children.map((child) => substUi(child, subst)) };
  }
  if (node.k === "text") return { ...node, parts: node.parts.map((part) => (part.k === "expr" ? { ...part, e: substExpr(part.e, subst) } : part)) };
  if (node.k === "button") return { ...node, action: substAction(node.action, subst) };
  if (node.k === "if") {
    return { ...node, cond: substExpr(node.cond, subst), then: node.then.map((child) => substUi(child, subst)), else: node.else.map((child) => substUi(child, subst)) };
  }
  if (node.k === "for") {
    return {
      ...node,
      args: node.args.map((arg) => substExpr(arg, subst)),
      key: node.key ? substExpr(node.key, subst) : null,
      source: node.source ? substExpr(node.source, subst) : null,
      children: node.children.map((child) => substUi(child, subst)),
    };
  }
  if (node.k === "component") {
    return {
      ...node,
      args: node.args.map((arg) => ({
        ...arg,
        expr: arg.expr ? substExpr(arg.expr, subst) : undefined,
        action: arg.action ? substAction(arg.action, subst) : undefined,
      })),
    };
  }
  if (node.k === "input") {
    const mapCall = (call: { name: string; args: SExpr[] } | null) => (call ? { ...call, args: call.args.map((arg) => substExpr(arg, subst)) } : null);
    return { ...node, call: mapCall(node.call), else: mapCall(node.else) };
  }
  return node;
}

function substAction(action: Action, subst: Subst): Action {
  if (action.k === "call" && action.args.length === 0 && subst.actions.has(action.name)) {
    const passed = subst.actions.get(action.name)!;
    return substAction(passed, { exprs: subst.exprs, actions: new Map() });
  }
  if (action.k === "call" || action.k === "go") return { ...action, args: action.args.map((arg) => substExpr(arg, subst)) };
  if (action.k === "assign") return { ...action, expr: substExpr(action.expr, subst) };
  return action;
}

export function substExpr(expr: SExpr, subst: { exprs: Map<string, SExpr> }, bound = new Set<string>()): SExpr {
  if (expr.k === "name" && !bound.has(expr.n) && subst.exprs.has(expr.n)) return subst.exprs.get(expr.n)!;
  if (expr.k === "unop") return { ...expr, a: substExpr(expr.a, subst, bound) };
  if (expr.k === "binop") return { ...expr, a: substExpr(expr.a, subst, bound), b: substExpr(expr.b, subst, bound) };
  if (expr.k === "field") return { ...expr, a: substExpr(expr.a, subst, bound) };
  if (expr.k === "index") return { ...expr, a: substExpr(expr.a, subst, bound), i: substExpr(expr.i, subst, bound) };
  if (expr.k === "call" || expr.k === "preview") return { ...expr, args: expr.args.map((arg) => substExpr(arg, subst, bound)) };
  if (expr.k === "list") return { ...expr, xs: expr.xs.map((item) => substExpr(item, subst, bound)) };
  if (expr.k === "currency") return { ...expr, a: substExpr(expr.a, subst, bound) };
  if (expr.k === "some") return { ...expr, value: substExpr(expr.value, subst, bound) };
  if (expr.k === "is") return { ...expr, a: substExpr(expr.a, subst, bound) };
  if (expr.k === "if") return { ...expr, cond: substExpr(expr.cond, subst, bound), then: substExpr(expr.then, subst, bound), else: substExpr(expr.else, subst, bound) };
  if (expr.k === "declassify") return { ...expr, expr: substExpr(expr.expr, subst, bound) };
  if (expr.k === "forgotten") return { ...expr, subject: substExpr(expr.subject, subst, bound) };
  if (expr.k === "method") return { ...expr, recv: substExpr(expr.recv, subst, bound), args: expr.args.map((arg) => substExpr(arg, subst, bound)) };
  if (expr.k === "record") return { ...expr, fields: expr.fields.map((field) => ({ ...field, value: substExpr(field.value, subst, bound) })) };
  if (expr.k === "fold") {
    const inner = new Set(bound);
    inner.add(expr.acc);
    inner.add(expr.item);
    return { ...expr, list: substExpr(expr.list, subst, bound), init: substExpr(expr.init, subst, bound), body: substExpr(expr.body, subst, inner) };
  }
  if (expr.k === "map") {
    const inner = new Set(bound);
    inner.add(expr.item);
    return { ...expr, list: substExpr(expr.list, subst, bound), body: substExpr(expr.body, subst, inner) };
  }
  return expr;
}
