import { fail, type Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Action, Ui } from "../../syntax/ui.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Program } from "../program.ts";
import { childExprs, innerUis, mapChildExprs, mapUiExprs } from "../walk.ts";

type Subst = { exprs: Map<string, SExpr>; actions: Map<string, Action> };

let renamed = 0;

// The nodes of a screen with each component put in its place: a copy of the component's nodes, with its arguments
// in place of its parameters.
export function expandUi(ui: Ui[], components: Map<string, Item & { k: "component" }>, depth: number): Ui[] {
  return ui.flatMap((node) => {
    if (node.k === "component") {
      const component = components.get(node.name);
      if (!component) fail(node.span, `unknown component ${node.name}`);
      if (depth > 8) fail(node.span, "component nesting is too deep");
      const subst = bindComponent(component, node.args, node.span);
      return expandUi(component.ui.map((child) => substUi(structuredClone(child), subst)), components, depth + 1);
    }
    for (const inner of innerUis(node)) inner.splice(0, inner.length, ...expandUi(inner, components, depth));
    return [node];
  });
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

// A node of a component's copy, with the component's arguments in place of its parameters, changed in place. An
// action the component was given is put where it calls it, as the screen wrote it: it names the screen's names, and
// not the component's.
function substUi(node: Ui, subst: Subst): Ui {
  // The loop name of a component is its own: it is renamed, so an argument that names the same thing as the screen
  // is not taken for the component's row. A name with a quote in it cannot be written in a program.
  let inner = subst;
  const key = node.k === "for" ? node.key : null;
  if (node.k === "for") {
    const fresh = `${node.item}'${++renamed}`;
    inner = { ...subst, exprs: new Map(subst.exprs).set(node.item, { k: "name", n: fresh, span: node.span } as SExpr) };
    node.item = fresh;
  }
  mapUiExprs(node, (e) => substExpr(e, subst));
  if (node.k === "for" && key) node.key = substExpr(key, inner);
  if (node.k === "button") node.action = givenAction(node.action, subst);
  if (node.k === "component") for (const arg of node.args) if (arg.action) arg.action = givenAction(arg.action, subst);
  for (const children of innerUis(node)) children.splice(0, children.length, ...children.map((child) => substUi(child, inner)));
  return node;
}

// The action a component was given for a parameter it calls, `on_press()`, or the action as it is.
function givenAction(action: Action, subst: Subst): Action {
  if (action.k === "call" && action.args.length === 0 && subst.actions.has(action.name)) return structuredClone(subst.actions.get(action.name)!);
  return action;
}

export function substExpr(expr: SExpr, subst: { exprs: Map<string, SExpr> }, bound = new Set<string>()): SExpr {
  if (expr.k === "name" && !bound.has(expr.n) && subst.exprs.has(expr.n)) return subst.exprs.get(expr.n)!;
  // A fold or a map inside a component names its own row and sum, renamed in the same way.
  if (expr.k === "fold") {
    const acc = `${expr.acc}'${++renamed}`;
    const item = `${expr.item}'${++renamed}`;
    const inner = { exprs: new Map(subst.exprs).set(expr.acc, { k: "name", n: acc, span: expr.span } as SExpr).set(expr.item, { k: "name", n: item, span: expr.span } as SExpr) };
    return { ...expr, acc, item, list: substExpr(expr.list, subst, bound), init: substExpr(expr.init, subst, bound), body: substExpr(expr.body, inner, bound) };
  }
  if (expr.k === "map") {
    const item = `${expr.item}'${++renamed}`;
    const inner = { exprs: new Map(subst.exprs).set(expr.item, { k: "name", n: item, span: expr.span } as SExpr) };
    return { ...expr, item, list: substExpr(expr.list, subst, bound), ...(expr.init ? { init: substExpr(expr.init, subst, bound) } : {}), body: substExpr(expr.body, inner, bound) };
  }
  return mapChildExprs(expr, (child) => substExpr(child, subst, bound));
}

// A component reads what it is given and what the whole program declares, and nothing of the screen it is put
// in: a name it is not given would be whatever that screen calls by it.
export function checkComponents(prog: Program) {
  const declared = new Set<string>([
    ...prog.shared.keys(), ...prog.pures.keys(), ...prog.effects.keys(), ...prog.flows.keys(), ...prog.tags.keys(),
    ...prog.enums.keys(), ...prog.records.keys(), ...prog.screens.keys(), ...prog.components.keys(),
    "caller", "operator", "clock", "presence", "anyone", "Id",
  ]);
  for (const component of prog.components.values()) {
    const given = new Set(component.params.map((param) => param.name));
    const check = (e: SExpr, inner: Set<string>) => {
      if (e.k === "name" && !inner.has(e.n) && !given.has(e.n) && !declared.has(e.n)) {
        fail(e.span, `component ${component.name} reads ${e.n}, which it is not given`, `give it: component ${component.name}(${[...given, e.n].join(", ")}: ...)`);
      }
      if (e.k === "fold") {
        check(e.list, inner);
        check(e.init, inner);
        check(e.body, new Set([...inner, e.acc, e.item]));
        return;
      }
      if (e.k === "map") {
        check(e.list, inner);
        if (e.init) check(e.init, inner);
        check(e.body, new Set([...inner, e.item]));
        return;
      }
      if (e.k === "is" && e.pattern.k === "some") inner.add(e.pattern.name);
      for (const child of childExprs(e)) check(child, inner);
    };
    // What a node binds: `is some(x)` in an if's condition binds `x` in its first branch, and a `for` its row in its
    // key and its children.
    const visit = (ui: Ui[], bound: Set<string>) => {
      for (const node of ui) {
        const own = node.k === "if" ? new Set(bound) : bound;
        const row = node.k === "for" ? new Set([...bound, node.item]) : bound;
        const key = node.k === "for" ? node.key : null;
        mapUiExprs(node, (e) => {
          check(e, e === key ? row : own);
          return e;
        });
        if (node.k === "if") {
          visit(node.then, own);
          visit(node.else, bound);
        } else for (const inner of innerUis(node)) visit(inner, row);
      }
    };
    visit(component.ui, new Set());
  }
}

