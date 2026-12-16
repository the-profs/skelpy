import { fail, type Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Action, Attr, Ui } from "../../syntax/ui.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Program } from "../program.ts";
import { childExprs, eachUi, innerUis, mapChildExprs, mapUiExprs } from "../walk.ts";

// The names a program's components and setups make for what they copy, numbered in the order the program is read, so
// a program gives the same names each time it is compiled, whatever else the process compiled before.
export type Made = { n: number };

// A name made for a copy, with a quote that a program cannot write.
function fresh(made: Made, name: string): string {
  return `${name}'${++made.n}`;
}

// `owns` renames a component's own values for one instance, which its actions assign by name.
type Subst = { exprs: Map<string, SExpr>; actions: Map<string, Action>; owns?: Map<string, string>; made: Made };

// The attributes that fall through to a component's root when it does not take them as props.
const FALLTHROUGH = /^(class|style|id|title|role|aria-[a-z-]+|data-[a-z-]+)$/;

// The nodes of a screen with each component put in its place: a copy of the component's nodes, with its arguments
// in place of its parameters, what it was given in place of its slots, and the attributes that fall through on its
// root. Each instance's own values are renamed for it, and kept on it.
export function expandUi(ui: Ui[], components: Map<string, Item & { k: "component" }>, made: Made, depth: number, chain: string[] = [], widgets: Map<string, Item & { k: "widget" }> = new Map()): Ui[] {
  return ui.flatMap((node) => {
    if (node.k === "component" && widgets.has(node.name)) return [widgetNode(widgets.get(node.name)!, node)];
    if (node.k === "component") {
      const component = components.get(node.name);
      if (!component) fail(node.span, `unknown component ${node.name}`);
      if (chain.includes(node.name)) fail(node.span, `component ${node.name} holds itself: ${[...chain.slice(chain.indexOf(node.name)), node.name].join(" -> ")}`, "a component shows what it is given, and a list of them is a for");
      if (depth > 8) fail(node.span, "component nesting is too deep");
      const subst = bindComponent(component, node.args, node.attrs ?? [], node.span, made);
      const renamed = new Map<string, string>();
      for (const own of component.own ?? []) if (own.k === "own") renamed.set(own.name, fresh(made, own.name));
      for (const [name, fresh] of renamed) subst.exprs.set(name, { k: "name", n: fresh, span: node.span });
      subst.owns = renamed;
      const owns = (component.own ?? []).flatMap((own) => (own.k === "own" ? [{ name: renamed.get(own.name)!, expr: substExpr(structuredClone(own.expr), subst) }] : []));
      let body = component.ui.map((child) => substUi(structuredClone(child), subst));
      // What the component is given for its slots is the user's, put in place where the user wrote it: a Card in
      // the slot of a Card is two cards, and not a card that holds itself.
      const slots = (node.slots ?? []).map((slot) => ({ name: slot.name, children: expandUi(slot.children, components, made, depth, chain, widgets) }));
      body = fillSlots(body, component, slots, node.span);
      fallThrough(body, component, node.attrs ?? []);
      const props = component.params.flatMap((param) => {
        const expr = subst.exprs.get(param.name);
        return expr && param.type.name !== "Action" ? [{ name: param.name, expr, type: param.type }] : [];
      });
      return [{ k: "given", component: component.name, props, owns, children: expandUi(body, components, made, depth + 1, [...chain, node.name], widgets), span: node.span }];
    }
    for (const inner of innerUis(node)) inner.splice(0, inner.length, ...expandUi(inner, components, made, depth, chain, widgets));
    return [node];
  });
}

// A widget used: each prop it is given, each event's action, and the attributes of its frame. It is given nothing
// to show inside it, which it draws itself, and each prop it takes that is not an Option.
function widgetNode(widget: Item & { k: "widget" }, node: Ui & { k: "component" }): Ui {
  const short = widget.name.slice(widget.name.lastIndexOf(".") + 1);
  if (node.slots?.length) fail(node.span, `${short} draws what it shows itself, and is given nothing inside it`, `<${short} ... />`);
  const props: (Ui & { k: "widget" })["props"] = [];
  const on: (Ui & { k: "widget" })["on"] = [];
  for (const arg of node.args) {
    if (arg.action) {
      const name = arg.name.slice("on_".length);
      const event = widget.events.find((one) => one.name === name);
      if (!event) fail(node.span, `${short} has no event ${name}`, widget.events.length ? widget.events.map((one) => `@${one.name}`).join(", ") : "it says its events in its import, on name(...)");
      on.push({ event: name, params: event.params, action: arg.action, span: node.span });
      continue;
    }
    const prop = widget.props.find((one) => one.name === arg.name);
    if (!prop) fail(node.span, `${short} takes no ${arg.name}`, widget.props.length ? widget.props.map((one) => `:${one.name}`).join(", ") : "it says its props in its import");
    props.push({ name: prop.name, expr: arg.expr!, type: prop.type });
  }
  for (const prop of widget.props) {
    if (prop.type.name !== "Option" && !props.some((given) => given.name === prop.name)) fail(node.span, `${short} needs ${prop.name}`, `:${prop.name}="..."`);
  }
  const attrs = node.attrs ?? [];
  for (const attr of attrs) if (!FALLTHROUGH.test(attr.name)) fail(attr.span, `${short} takes no ${attr.name}`, "a widget takes its props, with :, and class, style, id, title, role, aria-*, and data-* for its frame");
  return { k: "widget", name: widget.name, address: widget.address ?? "", props, on, attrs, span: node.span };
}

// A component's `<slot>`s with what its user gave them, which is written in the user's names and is not substituted,
// or what the slot holds when it was given nothing.
function fillSlots(body: Ui[], component: Item & { k: "component" }, given: { name: string; children: Ui[] }[], span: Span): Ui[] {
  const used = new Set<string>();
  const fill = (nodes: Ui[]): Ui[] =>
    nodes.flatMap((node) => {
      if (node.k === "slot") {
        used.add(node.name);
        const mine = given.find((slot) => slot.name === node.name);
        return mine ? structuredClone(mine.children) : fill(node.children);
      }
      for (const inner of innerUis(node)) inner.splice(0, inner.length, ...fill(inner));
      return [node];
    });
  const out = fill(body);
  for (const slot of given) {
    if (!used.has(slot.name)) fail(span, slot.name ? `${component.name} has no slot ${slot.name}` : `${component.name} has no <slot>, and is given what to show inside it`, slot.name ? undefined : `<${component.name} ... />`);
  }
  return out;
}

// The attributes a component's user wrote that it does not take as props, on its root: `class` and `style` added to
// the root's own, any other in place of the root's.
function fallThrough(body: Ui[], component: Item & { k: "component" }, attrs: Attr[]) {
  const rest = attrs.filter((attr) => !component.params.some((param) => param.name === attr.name));
  if (rest.length === 0) return;
  const root = body.length === 1 && body[0]!.k === "el" ? body[0]! : null;
  for (const attr of rest) {
    if (!FALLTHROUGH.test(attr.name)) fail(attr.span, `${component.name} takes no ${attr.name}`, `a component takes its props, and class, style, id, title, role, aria-*, and data-* for its root`);
    if (!root) fail(attr.span, `the root of ${component.name} is not one element, so ${attr.name} has nowhere to go`, "put what it shows inside one element");
    const there = root.attrs.find((mine) => mine.name === attr.name);
    if (there && (attr.name === "class" || attr.name === "style")) {
      there.parts = [...there.parts, { k: "lit", s: attr.name === "class" ? " " : "; " }, ...attr.parts];
      if (attr.bound) there.bound = true;
    } else if (there) {
      root.attrs.splice(root.attrs.indexOf(there), 1, attr);
    } else root.attrs.push(attr);
  }
}

function bindComponent(
  component: Item & { k: "component" },
  given: { name: string; expr?: SExpr; action?: Action }[],
  attrs: Attr[],
  span: Span,
  made: Made,
): Subst {
  const exprs = new Map<string, SExpr>();
  const actions = new Map<string, Action>();
  // A prop written as a plain attribute, `title="Tonight"` or `title="{n} seats"`, is given that text.
  const args = [...given];
  for (const attr of attrs) {
    if (!component.params.some((param) => param.name === attr.name)) continue;
    if (given.some((arg) => arg.name === attr.name)) fail(attr.span, `${attr.name} is given twice`);
    const text: SExpr = attr.parts.every((part) => part.k === "lit")
      ? { k: "text", s: attr.parts.map((part) => (part.k === "lit" ? part.s : "")).join(""), span: attr.span }
      : { k: "interp", parts: attr.parts, span: attr.span };
    args.push({ name: attr.name, expr: attr.bound && attr.parts.length === 1 && attr.parts[0]!.k === "expr" ? attr.parts[0]!.e : text });
  }
  for (const arg of args) {
    if (arg.name !== "" && !component.params.some((param) => param.name === arg.name)) {
      fail(span, `${component.name} has no ${arg.name.startsWith("on_") ? `event @${arg.name.slice(3)}` : `prop ${arg.name}`}`);
    }
  }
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
  return { exprs, actions, made };
}

// An action of a component: one it was given, as its user wrote it, or its own, with its own values renamed.
function ownAction(action: Action, subst: Subst): Action {
  const given = givenAction(action, subst);
  if (given !== action) return given;
  if (action.k === "assign" && subst.owns?.has(action.name)) action.name = subst.owns.get(action.name)!;
  return action;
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
    const renamed = fresh(subst.made, node.item);
    inner = { ...subst, exprs: new Map(subst.exprs).set(node.item, { k: "name", n: renamed, span: node.span } as SExpr) };
    node.item = renamed;
  }
  mapUiExprs(node, (e) => substExpr(e, subst));
  if (node.k === "for" && key) node.key = substExpr(key, inner);
  if (node.k === "component") for (const arg of node.args) if (arg.action) arg.action = ownAction(arg.action, subst);
  if (node.k === "el") {
    for (const on of node.on) on.action = ownAction(on.action, subst);
    if (node.model && subst.owns?.has(node.model.name)) node.model.name = subst.owns.get(node.model.name)!;
  }
  for (const children of innerUis(node)) children.splice(0, children.length, ...children.map((child) => substUi(child, inner)));
  return node;
}

// The action a component was given for a parameter it calls, `on_press()`, or the action as it is.
function givenAction(action: Action, subst: Subst): Action {
  if (action.k === "call" && action.args.length === 0 && subst.actions.has(action.name)) return structuredClone(subst.actions.get(action.name)!);
  return action;
}

export function substExpr(expr: SExpr, subst: { exprs: Map<string, SExpr>; made: Made }, bound = new Set<string>()): SExpr {
  if (expr.k === "name" && !bound.has(expr.n) && subst.exprs.has(expr.n)) return subst.exprs.get(expr.n)!;
  // A fold or a map inside a component names its own row and sum, renamed in the same way.
  if (expr.k === "fold") {
    const acc = fresh(subst.made, expr.acc);
    const item = fresh(subst.made, expr.item);
    const inner = { made: subst.made, exprs: new Map(subst.exprs).set(expr.acc, { k: "name", n: acc, span: expr.span } as SExpr).set(expr.item, { k: "name", n: item, span: expr.span } as SExpr) };
    return { ...expr, acc, item, list: substExpr(expr.list, subst, bound), init: substExpr(expr.init, subst, bound), body: substExpr(expr.body, inner, bound) };
  }
  if (expr.k === "map") {
    const item = fresh(subst.made, expr.item);
    const inner = { made: subst.made, exprs: new Map(subst.exprs).set(expr.item, { k: "name", n: item, span: expr.span } as SExpr) };
    return { ...expr, item, list: substExpr(expr.list, subst, bound), ...(expr.init ? { init: substExpr(expr.init, subst, bound) } : {}), body: substExpr(expr.body, inner, bound), ...(expr.where ? { where: substExpr(expr.where, inner, bound) } : {}) };
  }
  return mapChildExprs(expr, (child) => substExpr(child, subst, bound));
}

// A component reads what it is given and what the whole program declares, and nothing of the screen it is put
// in: a name it is not given would be whatever that screen calls by it.
// A derived value of a screen or a component (docs/design/views.md): each read of its name in the template is its
// expression, so it is worked out again where it is read, and keeps the marks of what it reads. It is read only: an
// action that sets it or an input bound to it does not compile, and its name is its own, as every name of a setup.
export function derive(item: Item & ({ k: "screen" } | { k: "component" }), made: Made) {
  const exprs = new Map<string, SExpr>();
  for (const stmt of item.own ?? []) {
    if (stmt.k === "derived") exprs.set(stmt.name, substExpr(stmt.expr, { exprs, made }));
  }
  if (exprs.size === 0) return;
  eachUi(item.ui, (node) => {
    // A component's events, a widget's among them, are actions too.
    const actions = node.k === "el" ? node.on.map((on) => on.action) : node.k === "component" ? node.args.flatMap((arg) => (arg.action ? [arg.action] : [])) : [];
    for (const action of actions) if (action.k === "assign" && exprs.has(action.name)) fail(action.span, `${action.name} is derived: it is worked out from what it reads, and nothing sets it`, "set what it reads, or make it a local");
    if (node.k !== "el") return;
    if (node.model && exprs.has(node.model.name)) fail(node.model.span, `${node.model.name} is derived: it is worked out from what it reads, and an input does not hold it`, "bind the input to a local");
  });
  const visit = (ui: Ui[]) => {
    for (const node of ui) {
      mapUiExprs(node, (e) => substExpr(e, { exprs, made }));
      for (const inner of innerUis(node)) visit(inner);
    }
  };
  visit(item.ui);
}

export function checkComponents(prog: Program) {
  const declared = new Set<string>([
    ...prog.shared.keys(), ...prog.pures.keys(), ...prog.effects.keys(), ...prog.flows.keys(), ...prog.tags.keys(),
    ...prog.enums.keys(), ...prog.records.keys(), ...prog.screens.keys(), ...prog.components.keys(),
    "caller", "operator", "clock", "presence", "anyone", "Id",
  ]);
  for (const component of prog.components.values()) {
    const given = new Set([...component.params.map((param) => param.name), ...(component.own ?? []).flatMap((own) => (own.k === "own" ? [own.name] : []))]);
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
        if (e.where) check(e.where, new Set([...inner, e.item]));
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

