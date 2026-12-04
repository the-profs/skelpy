import { fail, type Span } from "./errors.ts";
import type { SExpr } from "./expr.ts";
import type { Item, Stmt } from "./parser.ts";
import type { Action, Ui } from "./ui.ts";
import { analyzeEffect, showIdentity } from "./check/effects.ts";
import { checkCrossings, checkPayload } from "./check/payload.ts";
import { checkPersonal } from "./check/personal.ts";
import { FLOW_CAP, type Program, type PureKind } from "./check/program.ts";
import { checkReplica } from "./check/replica.ts";
import { checkMigrates } from "./check/schema.ts";
import { childExprs, idents, walkExpr, walkItem, walkUi } from "./check/walk.ts";

export type { Program, PureKind, QueueNeed } from "./check/program.ts";
export { FLOW_CAP } from "./check/program.ts";
export { effectNeeds, reachablePures } from "./check/effects.ts";
export type { SchemaHeader } from "./check/schema.ts";
export { assertSchema, schemaHeader } from "./check/schema.ts";
export { personalField } from "./check/personal.ts";

export function compile(source: string, items: Item[]): Program {
  const prog: Program = {
    items,
    shared: new Map(),
    records: new Map(),
    views: new Map(),
    messages: new Map(),
    pures: new Map(),
    effects: new Map(),
    screens: new Map(),
    flows: new Map(),
    enums: new Map(),
    tags: new Map(),
    migrates: [],
    everies: [],
    gates: [],
    secrets: [],
    components: new Map(),
    version: new Map(),
    tests: [],
    pureKind: new Map(),
  };
  for (const item of items) {
    if (item.k === "shared") prog.shared.set(item.name, item);
    if (item.k === "record") prog.records.set(item.name, item);
    if (item.k === "view") prog.views.set(item.name, item);
    if (item.k === "message") prog.messages.set(item.name, item);
    if (item.k === "pure") prog.pures.set(item.name, item);
    if (item.k === "effect") prog.effects.set(item.name, item);
    if (item.k === "screen") prog.screens.set(item.name, item);
    if (item.k === "flow") prog.flows.set(item.name, item);
    if (item.k === "enum") {
      prog.enums.set(item.name, item);
      for (const tag of item.tags) {
        if (!/^[A-Z][A-Za-z0-9_]*$/.test(tag)) fail(item.span, `tag ${tag} must be CapitalCase`);
        if (prog.tags.has(tag)) fail(item.span, `tag ${tag} is already declared`);
        prog.tags.set(tag, item.name);
      }
    }
    if (item.k === "migrate") prog.migrates.push(item);
    if (item.k === "every") prog.everies.push(item);
    if (item.k === "gate") prog.gates.push(item);
    if (item.k === "secret") prog.secrets.push(item);
    if (item.k === "component") prog.components.set(item.name, item);
    if (item.k === "test") prog.tests.push(item);
  }
  for (const screen of prog.screens.values()) screen.ui = expandUi(screen.ui, prog.components, 0);
  for (const record of prog.records.values()) {
    for (const field of record.fields) {
      if (field.type.name === record.name) fail(field.type.span, `${record.name} cannot contain itself`);
    }
  }
  for (const effect of prog.effects.values()) {
    for (const param of effect.params) {
      if (!param.secret) continue;
      const leaks = (stmts: Stmt[]): boolean => stmts.some((stmt) => (stmt.k === "write" && stmt.expr.k === "name" && stmt.expr.n === param.name) || (stmt.k === "if" && (leaks(stmt.then) || leaks(stmt.else))));
      if (leaks(effect.body)) fail(param.span, "a secret cannot be stored");
    }
  }
  for (const effect of prog.effects.values()) {
    const first = effect.body[0];
    if (!first || first.k !== "allow") fail(effect.span, `effect ${effect.name} must start with allow`);
    const found = analyzeEffect(prog, effect);
    if (found.identities.size > 1) {
      const shown = [...found.identities].sort().map(showIdentity).join(" and ");
      fail(effect.span, `effect ${effect.name} touches ${shown}`);
    }
    for (const miss of found.missing) {
      fail(miss.span, `effect ${effect.name} must locks ${miss.name}`);
    }
    checkCrossings(effect, prog);
    checkPayload(effect, prog);
    checkReplica(effect, prog);
  }
  for (const shared of prog.shared.values()) {
    if (!shared.replicaOf) continue;
    if (shared.replicaOf === shared.name) fail(shared.span, `${shared.name} cannot copy itself`);
    const source = prog.shared.get(shared.replicaOf);
    if (!source) fail(shared.span, `unknown shared ${shared.replicaOf}`);
    if (source?.replicaOf) fail(shared.span, `${shared.replicaOf} is a replica`);
  }
  for (const message of prog.messages.values()) {
    if (prog.views.has(message.name)) fail(message.span, `${message.name} is already a view`);
    if (!message.allow) fail(message.span, `message ${message.name} must allow`);
    const record = prog.records.get(message.of);
    if (!record) fail(message.span, `unknown record ${message.of}`);
    for (const name of message.fields) {
      if (!record?.fields.some((field) => field.name === name)) fail(message.span, `${name} is not a field of ${message.of}`);
    }
  }
  for (const pure of prog.pures.values()) {
    if (writesShared(pure.body)) fail(pure.span, "a pure cannot write shared state");
    walkExpr(pure.body, (e) => rejectIdNew(e));
    const names = idents(pure.body);
    if ([...prog.screens.values()].some((s) => s.presence.some((p) => p.k === "presence" && names.has(p.name)))) {
      fail(pure.span, "a pure cannot read presence");
    }
    prog.pureKind.set(pure.name, classify(pure.body, prog));
  }
  for (let hop = 0; hop < prog.pures.size; hop++) {
    for (const pure of prog.pures.values()) {
      if (callsServerPure(pure.body, prog)) prog.pureKind.set(pure.name, "server");
    }
  }
  for (const screen of prog.screens.values()) {
    const hidden = hiddenFields(screen, prog);
    for (const local of [...screen.locals, ...screen.presence]) {
      if (local.k === "local" || local.k === "presence") walkExpr(local.expr, (e) => rejectIdNew(e));
    }
    if (screen.allow) walkExpr(screen.allow, (e) => rejectIdNew(e));
    checkFors(screen.ui, prog);
    checkInputs(screen.ui, prog);
    walkUi(screen.ui, (e) => {
      rejectIdNew(e);
      if ((e.k === "field" || e.k === "name") && hidden.has(e.k === "field" ? e.name : e.n)) {
        const shown = e.k === "field" ? e.name : e.n;
        fail(e.span, `${shown} is not in the views this screen sees`);
      }
      if (e.k === "preview") {
        const kind = prog.pureKind.get(e.name);
        if (!prog.pures.has(e.name)) fail(e.span, `unknown pure ${e.name}`);
        if (kind === "server") fail(e.span, `preview ${e.name} reads data the screen does not have`);
      }
    });
    for (const p of screen.presence) {
      if (p.k === "presence" && prog.shared.has(p.name)) {
        fail(p.span, "presence cannot use a shared name");
      }
    }
  }
  for (const effect of prog.effects.values()) {
    for (const stmt of effect.body) {
      if (stmt.k === "write" && stmt.path.root !== "" ) {
        const presenceNames = new Set<string>();
        for (const s of prog.screens.values()) {
          for (const p of s.presence) if (p.k === "presence") presenceNames.add(p.name);
        }
        if (presenceNames.has(stmt.path.root)) fail(stmt.span, "presence cannot be written into shared state");
      }
    }
  }
  checkMigrates(prog);
  checkPersonal(prog);
  for (const flow of prog.flows.values()) checkFlow(flow, prog);
  for (const item of items) walkItem(item, (e) => checkValueExpr(e, prog));
  void source;
  return prog;
}

function expandUi(ui: Ui[], components: Map<string, Item & { k: "component" }>, depth: number): Ui[] {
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

function substUi(node: Ui, subst: { exprs: Map<string, SExpr>; actions: Map<string, Action> }): Ui {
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

function substAction(action: Action, subst: { exprs: Map<string, SExpr>; actions: Map<string, Action> }): Action {
  if (action.k === "call" && action.args.length === 0 && subst.actions.has(action.name)) {
    const passed = subst.actions.get(action.name)!;
    return substAction(passed, { exprs: subst.exprs, actions: new Map() });
  }
  if (action.k === "call" || action.k === "go") return { ...action, args: action.args.map((arg) => substExpr(arg, subst)) };
  if (action.k === "assign") return { ...action, expr: substExpr(action.expr, subst) };
  return action;
}

function substExpr(expr: SExpr, subst: { exprs: Map<string, SExpr> }): SExpr {
  if (expr.k === "name" && subst.exprs.has(expr.n)) return subst.exprs.get(expr.n)!;
  if (expr.k === "unop") return { ...expr, a: substExpr(expr.a, subst) };
  if (expr.k === "binop") return { ...expr, a: substExpr(expr.a, subst), b: substExpr(expr.b, subst) };
  if (expr.k === "field") return { ...expr, a: substExpr(expr.a, subst) };
  if (expr.k === "index") return { ...expr, a: substExpr(expr.a, subst), i: substExpr(expr.i, subst) };
  if (expr.k === "call" || expr.k === "preview") return { ...expr, args: expr.args.map((arg) => substExpr(arg, subst)) };
  if (expr.k === "list") return { ...expr, xs: expr.xs.map((item) => substExpr(item, subst)) };
  if (expr.k === "currency") return { ...expr, a: substExpr(expr.a, subst) };
  if (expr.k === "some") return { ...expr, value: substExpr(expr.value, subst) };
  if (expr.k === "is") return { ...expr, a: substExpr(expr.a, subst) };
  if (expr.k === "if") return { ...expr, cond: substExpr(expr.cond, subst), then: substExpr(expr.then, subst), else: substExpr(expr.else, subst) };
  if (expr.k === "declassify") return { ...expr, expr: substExpr(expr.expr, subst) };
  return expr;
}

function checkFors(ui: Ui[], prog: Program) {
  for (const node of ui) {
    if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") checkFors(node.children, prog);
    if (node.k === "if") {
      checkFors(node.then, prog);
      checkFors(node.else, prog);
    }
    if (node.k === "for") {
      if (node.source) {
        if (!presenceRoot(node.source)) fail(node.span, "a for over presence reads presence.name");
        checkFors(node.children, prog);
        continue;
      }
      const flow = prog.flows.get(node.flow);
      if (!flow) {
        if (prog.shared.has(node.flow)) fail(node.span, `for over ${node.flow} needs a flow`);
        fail(node.span, `unknown flow ${node.flow}`);
      }
      if (node.args.length !== flow.params.length) fail(node.span, `flow ${flow.name} takes ${flow.params.length} arguments`);
      checkFors(node.children, prog);
    }
  }
}

function presenceRoot(expr: SExpr): boolean {
  if (expr.k === "name") return expr.n === "presence";
  if (expr.k === "field") return presenceRoot(expr.a);
  return false;
}

function checkInputs(ui: Ui[], prog: Program) {
  for (const node of ui) {
    if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") checkInputs(node.children, prog);
    if (node.k === "if") {
      checkInputs(node.then, prog);
      checkInputs(node.else, prog);
    }
    if (node.k === "for") checkInputs(node.children, prog);
    if (node.k === "input" && node.check) {
      if (!prog.pures.has(node.check)) fail(node.span, `unknown pure ${node.check}`);
      if (prog.pureKind.get(node.check) === "server") fail(node.span, `check ${node.check} reads data the screen does not have`);
    }
  }
}

function checkFlow(flow: Item & { k: "flow" }, prog: Program) {
  if (flow.limit > FLOW_CAP) fail(flow.span, `limit ${flow.limit} is above the server ceiling ${FLOW_CAP}`);
  if (!prog.shared.has(flow.collection)) fail(flow.span, `unknown collection ${flow.collection}`);
  const view = flow.view ? prog.views.get(flow.view) : undefined;
  if (flow.view && !view && prog.messages.has(flow.view)) fail(flow.span, `${flow.view} is a message, not a view`);
  if (flow.view && !view) fail(flow.span, `unknown view ${flow.view}`);
  const record = view ? prog.records.get(view.of) : undefined;
  if (view && !record) fail(flow.span, `unknown record ${view.of}`);
  const fields = new Set(record?.fields.map((f) => f.name) ?? []);
  if (flow.sort && record && !fields.has(flow.sort)) fail(flow.span, `${flow.sort} is not a field of ${record.name}`);
  if (!flow.where || !record) return;
  const known = new Set<string>([...fields, ...flow.params.map((p) => p.name), "caller", "anyone", ...prog.shared.keys(), ...prog.tags.keys()]);
  walkExpr(flow.where, (e) => {
    if (e.k === "name" && !known.has(e.n)) fail(e.span, `${e.n} is not in scope for this flow`);
  });
}

function checkValueExpr(e: SExpr, prog: Program) {
  if (e.k === "text" && Buffer.byteLength(e.s) > 4096) fail(e.span, "text is over the byte ceiling");
  if (e.k === "binop" && e.op === "/" && (moneyish(e.a, prog) || moneyish(e.b, prog))) fail(e.span, "money cannot be divided");
  if (e.k === "index" && e.i.k === "int" && e.a.k === "name" && prog.shared.get(e.a.n)?.init.k === "list") {
    fail(e.span, `${e.a.n} is indexed by Id`);
  }
  if (e.k === "binop" && (e.op === "==" || e.op === "!=") && (isOptionExpr(e.a) || isOptionExpr(e.b))) {
    fail(e.span, "== is not defined on Option");
  }
  if (e.k === "call" && prog.views.has(e.name)) fail(e.span, `${e.name} is a view, not a message`);
  if (e.k === "call" && prog.messages.has(e.name) && e.args.length !== 1) fail(e.span, `message ${e.name} takes the record`);
  if (e.k === "name" && /^[A-Z]/.test(e.n) && e.n !== "Id" && !prog.tags.has(e.n)) {
    fail(e.span, `unknown tag ${e.n}`);
  }
  if (e.k === "is" && e.pattern.k === "tag" && !prog.tags.has(e.pattern.name)) {
    fail(e.span, `unknown tag ${e.pattern.name}`);
  }
  if (e.k === "method" && e.name === "query") {
    if (e.args[0]?.k !== "text") fail(e.span, "a query is a literal and its parameters stay separate");
    const recv = e.recv.k === "name" ? e.recv.n : "";
    const secret = prog.secrets.find((item) => item.name === recv);
    if (!secret || secret.source !== "connect") fail(e.span, "query is a method of a connect secret");
  }
  if (e.k === "method" && e.recv.k === "name" && e.recv.n === "Id") {
    for (const arg of e.args) checkValueExpr(arg, prog);
    return;
  }
  for (const child of childExprs(e)) checkValueExpr(child, prog);
}

function isOptionExpr(e: SExpr): boolean {
  return e.k === "none" || e.k === "some" || e.k === "index";
}

function rejectIdNew(e: SExpr) {
  if (e.k === "method" && e.name === "new" && e.recv.k === "name" && e.recv.n === "Id") {
    fail(e.span, "Id.new is only available inside an effect");
  }
}

function hiddenFields(screen: Item & { k: "screen" }, prog: Program): Set<string> {
  const hidden = new Set<string>();
  if (screen.sees.length === 0) return hidden;
  const allowed = new Set<string>();
  for (const see of screen.sees) {
    const view = prog.views.get(see);
    if (!view && prog.messages.has(see)) fail(screen.span, `${see} is a message, not a view`);
    if (!view) fail(screen.span, `unknown view ${see}`);
    for (const f of view.fields) allowed.add(f);
    const rec = prog.records.get(view.of);
    if (!rec) continue;
    for (const field of rec.fields) if (!view.fields.includes(field.name)) hidden.add(field.name);
  }
  for (const name of allowed) hidden.delete(name);
  return hidden;
}

function moneyish(expr: SExpr, prog: Program): boolean {
  if (expr.k === "money" || expr.k === "currency") return true;
  if (expr.k === "name" && prog.shared.get(expr.n)?.init.k === "money") return true;
  if (expr.k === "field") {
    for (const record of prog.records.values()) {
      const field = record.fields.find((item) => item.name === expr.name);
      if (field?.type.name === "Money") return true;
    }
  }
  return false;
}

function callsServerPure(expr: SExpr, prog: Program): boolean {
  if ((expr.k === "call" || expr.k === "preview") && prog.pureKind.get(expr.name) === "server") return true;
  return childExprs(expr).some((child) => callsServerPure(child, prog));
}

function classify(expr: SExpr, prog: Program): PureKind {
  const names = idents(expr);
  let view = false;
  for (const name of names) if (prog.shared.has(name)) view = true;
  if (readsHidden(expr, prog)) return "server";
  if (view) return "view";
  return "closed";
}

function readsHidden(expr: SExpr, prog: Program): boolean {
  const hidden = new Set<string>();
  for (const view of prog.views.values()) {
    const rec = prog.records.get(view.of);
    if (!rec) continue;
    for (const field of rec.fields) if (!view.fields.includes(field.name)) hidden.add(field.name);
  }
  let bad = false;
  const walk = (e: SExpr) => {
    if (e.k === "field" && hidden.has(e.name)) bad = true;
    if (e.k === "unop") walk(e.a);
    if (e.k === "binop") {
      walk(e.a);
      walk(e.b);
    }
    if (e.k === "field") walk(e.a);
    if (e.k === "index") {
      walk(e.a);
      walk(e.i);
    }
    if (e.k === "fold") {
      walk(e.list);
      walk(e.init);
      walk(e.body);
    }
    if (e.k === "map") {
      walk(e.list);
      walk(e.body);
    }
    if (e.k === "is") walk(e.a);
    if (e.k === "some") walk(e.value);
    if (e.k === "call" || e.k === "preview") for (const a of e.args) walk(a);
  };
  walk(expr);
  return bad;
}

function isBuiltin(name: string): boolean {
  return name === "anyone" || name === "caller" || name === "history" || name === "presence";
}

function writesShared(e: SExpr): boolean {
  return false;
}
