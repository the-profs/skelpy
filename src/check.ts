import { fail, type Span } from "./errors.ts";
import type { SExpr } from "./expr.ts";
import type { Item, Stmt } from "./parser.ts";
import type { Action, Ui } from "./ui.ts";

export type PureKind = "closed" | "view" | "server";

/** Server ceiling above any flow limit the program may declare. */
export const FLOW_CAP = 100;

export type Program = {
  items: Item[];
  shared: Map<string, Item & { k: "shared" }>;
  records: Map<string, Item & { k: "record" }>;
  views: Map<string, Item & { k: "view" }>;
  messages: Map<string, Item & { k: "message" }>;
  pures: Map<string, Item & { k: "pure" }>;
  effects: Map<string, Item & { k: "effect" }>;
  screens: Map<string, Item & { k: "screen" }>;
  flows: Map<string, Item & { k: "flow" }>;
  enums: Map<string, Item & { k: "enum" }>;
  tags: Map<string, string>;
  migrates: Array<Item & { k: "migrate" }>;
  everies: Array<Item & { k: "every" }>;
  gates: Array<Item & { k: "gate" }>;
  secrets: Array<Item & { k: "secret" }>;
  components: Map<string, Item & { k: "component" }>;
  version: Map<string, number>;
  tests: Array<Item & { k: "test" }>;
  pureKind: Map<string, PureKind>;
};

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

function childExprs(e: SExpr): SExpr[] {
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

function walkItem(item: Item, fn: (e: SExpr) => void) {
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

function walkStmts(stmts: Stmt[], fn: (e: SExpr) => void) {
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

function idents(e: SExpr, out = new Set<string>()): Set<string> {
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
    default:
      break;
  }
  return out;
}

function walkUi(ui: Ui[], fn: (e: SExpr) => void) {
  for (const node of ui) walkOne(node, fn);
}

function walkOne(node: Ui, fn: (e: SExpr) => void) {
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

function walkAction(a: { k: string; args?: SExpr[]; expr?: SExpr }, fn: (e: SExpr) => void) {
  if ("args" in a && a.args) for (const x of a.args) walkExpr(x, fn);
  if ("expr" in a && a.expr) walkExpr(a.expr, fn);
}

function walkExpr(e: SExpr, fn: (e: SExpr) => void) {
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

export type QueueNeed = {
  level: number;
  key: string;
  name: string;
  mode: "exclusive" | "intent";
  param?: string;
};

type Origin = "param" | "fresh" | "other";

export function reachablePures(prog: Program, screen: Item & { k: "screen" }): string[] {
  const names = new Set<string>();
  const consider = (name: string) => {
    if (names.has(name) || prog.pureKind.get(name) === "server") return;
    const pure = prog.pures.get(name);
    if (!pure) return;
    names.add(name);
    walkExpr(pure.body, (e) => {
      if ((e.k === "preview" || e.k === "call") && prog.pures.has(e.name)) consider(e.name);
      if (e.k === "name" && prog.pures.has(e.n)) consider(e.n);
    });
  };
  walkUi(screen.ui, (e) => {
    if ((e.k === "preview" || e.k === "call") && prog.pures.has(e.name)) consider(e.name);
    if (e.k === "name" && prog.pures.has(e.n)) consider(e.n);
  });
  const visit = (ui: Ui[]) => {
    for (const node of ui) {
      if (node.k === "input" && node.check) consider(node.check);
      if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") visit(node.children);
      if (node.k === "if") {
        visit(node.then);
        visit(node.else);
      }
      if (node.k === "for") visit(node.children);
    }
  };
  visit(screen.ui);
  return [...names];
}

export function effectNeeds(prog: Program, name: string): QueueNeed[] {
  const effect = prog.effects.get(name);
  if (!effect) return [];
  return [...analyzeEffect(prog, effect).needs, ...personalLocks(prog, effect)];
}

function checkReplica(effect: Item & { k: "effect" }, prog: Program) {
  const writes = new Set<string>();
  const collect = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "write" && stmt.path.steps.length === 0 && prog.shared.has(stmt.path.root) && !prog.shared.get(stmt.path.root)?.replicaOf) {
        writes.add(stmt.path.root);
      }
      if (stmt.k === "if") {
        collect(stmt.then);
        collect(stmt.else);
      }
      if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") collect(stmt.body);
    }
  };
  collect(effect.body);
  const visit = (stmts: Stmt[], alias: Map<string, string>) => {
    for (const stmt of stmts) {
      if (stmt.k === "let") {
        for (const name of idents(stmt.expr)) {
          const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
          if (of) alias.set(stmt.name, of);
        }
      }
      if (stmt.k === "allow" || stmt.k === "expect") scanReplica(stmt.expr, writes, prog, stmt.span, alias);
      if (stmt.k === "write") {
        const target = stmt.path.steps.length === 0 ? stmt.path.root : undefined;
        for (const name of idents(stmt.expr)) {
          const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
          if (!of) continue;
          const into = target ? prog.shared.get(target)?.replicaOf : undefined;
          if (into === of) continue;
          fail(stmt.span, `${name} is a replica of ${of}`);
        }
        scanReplica(stmt.expr, writes, prog, stmt.span, alias);
      }
      if (stmt.k === "after") {
        const args = [...stmt.args, ...(stmt.compensate?.args ?? [])];
        for (const arg of args) {
          for (const name of idents(arg)) {
            const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
            if (of) fail(stmt.span, `${name} is a replica of ${of}`);
          }
        }
      }
      if (stmt.k === "if") {
        scanReplica(stmt.cond, writes, prog, stmt.span, alias);
        visit(stmt.then, new Map(alias));
        visit(stmt.else, new Map(alias));
      }
      if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") visit(stmt.body, alias);
    }
  };
  visit(effect.body, new Map());
}

function scanReplica(expr: SExpr, writes: Set<string>, prog: Program, span: Span, alias: Map<string, string>) {
  if (expr.k === "binop" && (expr.op === "==" || expr.op === "!=")) {
    const left = idents(expr.a);
    const right = idents(expr.b);
    for (const name of left) {
      const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
      if (of && right.has(of)) fail(span, `${name} is a replica of ${of}`);
    }
    for (const name of right) {
      const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
      if (of && left.has(of)) fail(span, `${name} is a replica of ${of}`);
    }
  }
  for (const name of idents(expr)) {
    const of = alias.get(name) ?? prog.shared.get(name)?.replicaOf;
    if (of && writes.has(of)) fail(span, `${name} is a replica of ${of}`);
  }
  for (const child of childExprs(expr)) scanReplica(child, writes, prog, span, alias);
}

function checkPayload(effect: Item & { k: "effect" }, prog: Program) {
  const walk = (stmts: Stmt[], bound: Map<string, "row" | "record">) => {
    for (const stmt of stmts) {
      if (stmt.k === "let") {
        const kind = payloadKind(stmt.expr, prog, bound);
        if (kind) bound.set(stmt.name, kind);
      }
      if (stmt.k === "if") {
        walk(stmt.then, new Map(bound));
        walk(stmt.else, new Map(bound));
      }
      if (stmt.k === "after" && stmt.key) {
        for (const arg of stmt.args) rejectPayload(arg, bound, prog);
        if (stmt.compensate) for (const arg of stmt.compensate.args) rejectPayload(arg, bound, prog);
      }
      if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") walk(stmt.body, bound);
    }
  };
  walk(effect.body, new Map());
}

function payloadKind(expr: SExpr, prog: Program, bound: Map<string, "row" | "record">): "row" | "record" | null {
  if (expr.k === "record") return "record";
  if (expr.k === "field" && carriesRow(expr.a, prog, bound)) return "row";
  if (expr.k === "index" && expr.a.k === "name" && prog.shared.get(expr.a.n)?.init.k === "list") return "row";
  if (expr.k === "name") return bound.get(expr.n) ?? null;
  return null;
}

function carriesRow(expr: SExpr, prog: Program, bound: Map<string, "row" | "record">): boolean {
  if (expr.k === "call" && prog.messages.has(expr.name)) return false;
  if (expr.k === "index" && expr.a.k === "name" && prog.shared.get(expr.a.n)?.init.k === "list") return true;
  if (expr.k === "field") return carriesRow(expr.a, prog, bound);
  if (expr.k === "name") return bound.has(expr.n);
  return false;
}

function rejectPayload(expr: SExpr, bound: Map<string, "row" | "record">, prog: Program) {
  if (expr.k === "call" && prog.messages.has(expr.name)) return;
  if (expr.k === "call" && prog.views.has(expr.name)) fail(expr.span, `${expr.name} is a view, not a message`);
  if (expr.k === "record") fail(expr.span, "a record needs a message");
  if (carriesRow(expr, prog, bound)) fail(expr.span, "a row needs a message");
  if (expr.k === "list") for (const item of expr.xs) rejectPayload(item, bound, prog);
}

function checkCrossings(effect: Item & { k: "effect" }, prog: Program) {
  const seen = new Set<string>();
  const walk = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "after" && (stmt.key || stmt.compensate)) {
        if (!stmt.key) fail(stmt.span, "a crossing names a key");
        if (!stmt.compensate) fail(stmt.span, "a crossing names the effect that runs if the other rejects");
        if (!crossingKey(stmt.key, effect)) fail(stmt.key.span, "a crossing key is Text, Int, or Id");
        if (!prog.effects.has(stmt.name)) fail(stmt.span, `unknown effect ${stmt.name}`);
        if (!prog.effects.has(stmt.compensate.name)) fail(stmt.span, `unknown effect ${stmt.compensate.name}`);
        const mark = crossingMark(stmt.key);
        if (mark) {
          if (seen.has(mark)) fail(stmt.span, "a crossing key is used twice");
          seen.add(mark);
        }
      }
      if (stmt.k === "if") {
        walk(stmt.then);
        walk(stmt.else);
      }
      if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") walk(stmt.body);
    }
  };
  walk(effect.body);
}

function crossingKey(expr: SExpr, effect: Item & { k: "effect" }): boolean {
  if (expr.k === "text" || expr.k === "int") return true;
  if (expr.k !== "name") return false;
  if (expr.n === "caller") return true;
  const param = effect.params.find((item) => item.name === expr.n);
  return param?.type.name === "Text" || param?.type.name === "Int" || param?.type.name === "Id";
}

function crossingMark(expr: SExpr): string | null {
  if (expr.k === "text") return `t:${expr.s}`;
  if (expr.k === "int") return `i:${expr.n}`;
  if (expr.k === "name") return `n:${expr.n}`;
  return null;
}

function showIdentity(key: string): string {
  const cut = key.indexOf("\0");
  const collection = key.slice(0, cut);
  const who = key.slice(cut + 1);
  const name = who.startsWith("param:") || who.startsWith("fresh:") ? who.slice(who.indexOf(":") + 1) : who;
  return `${collection}[${name}]`;
}

function rowIdentity(expr: SExpr, origin: Map<string, Origin>): string | null {
  if (expr.k !== "name") return null;
  if (expr.n === "caller") return "caller";
  const kind = origin.get(expr.n);
  if (kind === "param" || kind === "fresh") return `${kind}:${expr.n}`;
  return null;
}

function analyzeEffect(prog: Program, effect: Item & { k: "effect" }): { needs: QueueNeed[]; missing: { name: string; span: Span }[]; identities: Set<string> } {
  const params = new Set(effect.params.map((p) => p.name));
  const locked = new Set(effect.locks);
  const scalars = new Set<string>();
  const rows = new Map<string, string>();
  const identities = new Set<string>();
  const missing: { name: string; span: Span }[] = [];
  const seenMissing = new Set<string>();

  const noteRow = (collection: string, index: SExpr, origin: Map<string, Origin>) => {
    const who = rowIdentity(index, origin);
    if (who) identities.add(`${collection}\0${who}`);
  };

  const demand = (name: string, span: Span) => {
    if (locked.has(name) || seenMissing.has(name)) return;
    seenMissing.add(name);
    missing.push({ name, span });
  };

  const walkExpr = (e: SExpr, origin: Map<string, Origin>, asIndexBase: boolean) => {
    if (e.k === "name" && !asIndexBase && isCollection(prog, e.n)) demand(e.n, e.span);
    if (e.k === "name" && !asIndexBase && prog.shared.has(e.n) && !isCollection(prog, e.n)) scalars.add(e.n);
    if (e.k === "index" && e.a.k === "name" && prog.shared.has(e.a.n)) {
      const kind = originOf(e.i, origin);
      const indexed = indexParam(e.i, origin);
      noteRow(e.a.n, e.i, origin);
      if (indexed && !locked.has(e.a.n)) rows.set(`${e.a.n}:${indexed}`, indexed);
      else if (kind !== "fresh") demand(e.a.n, e.span);
      walkExpr(e.a, origin, true);
      walkExpr(e.i, origin, false);
      return;
    }
    if (e.k === "unop") walkExpr(e.a, origin, false);
    if (e.k === "binop") {
      walkExpr(e.a, origin, false);
      walkExpr(e.b, origin, false);
    }
    if (e.k === "field") walkExpr(e.a, origin, false);
    if (e.k === "list") for (const x of e.xs) walkExpr(x, origin, false);
    if (e.k === "call" || e.k === "preview") for (const a of e.args) walkExpr(a, origin, false);
    if (e.k === "method") {
      walkExpr(e.recv, origin, false);
      for (const a of e.args) walkExpr(a, origin, false);
    }
    if (e.k === "fold") {
      walkExpr(e.list, origin, false);
      walkExpr(e.init, origin, false);
      walkExpr(e.body, origin, false);
    }
    if (e.k === "map") {
      walkExpr(e.list, origin, false);
      walkExpr(e.body, origin, false);
    }
    if (e.k === "is") walkExpr(e.a, origin, false);
    if (e.k === "some") walkExpr(e.value, origin, false);
    if (e.k === "list") for (const x of e.xs) walkExpr(x, origin, false);
  };

  const walkStmt = (stmt: Stmt, origin: Map<string, Origin>) => {
    if (stmt.k === "write") {
      const index = stmt.path.steps.find((s) => s.k === "index");
      if (!index && isCollection(prog, stmt.path.root)) demand(stmt.path.root, stmt.span);
      if (!index && prog.shared.has(stmt.path.root) && !isCollection(prog, stmt.path.root)) scalars.add(stmt.path.root);
      if (index && index.k === "index" && prog.shared.has(stmt.path.root)) {
        const kind = originOf(index.i, origin);
        const indexed = indexParam(index.i, origin);
        noteRow(stmt.path.root, index.i, origin);
        if (indexed && !locked.has(stmt.path.root)) rows.set(`${stmt.path.root}:${indexed}`, indexed);
        else if (kind !== "fresh") demand(stmt.path.root, stmt.span);
        walkExpr(index.i, origin, false);
      }
      walkExpr(stmt.expr, origin, false);
    }
    if (stmt.k === "allow" || stmt.k === "expect") walkExpr(stmt.expr, origin, false);
    if (stmt.k === "let") {
      walkExpr(stmt.expr, origin, false);
      if (originOf(stmt.expr, origin) === "fresh") origin.set(stmt.name, "fresh");
    }
    if (stmt.k === "if") {
      walkExpr(stmt.cond, origin, false);
      for (const s of stmt.then) walkStmt(s, new Map(origin));
      for (const s of stmt.else) walkStmt(s, new Map(origin));
    }
    if (stmt.k === "drop") {
      const index = stmt.path.steps.find((step) => step.k === "index");
      if (index?.k === "index" && prog.shared.has(stmt.path.root)) {
        const indexed = indexParam(index.i, origin);
        noteRow(stmt.path.root, index.i, origin);
        if (indexed && !locked.has(stmt.path.root)) rows.set(`${stmt.path.root}:${indexed}`, indexed);
        else if (originOf(index.i, origin) !== "fresh") demand(stmt.path.root, stmt.span);
      }
    }
    if (stmt.k === "after") {
      for (const arg of stmt.args) walkExpr(arg, origin, false);
      if (stmt.key) walkExpr(stmt.key, origin, false);
      if (stmt.compensate) for (const arg of stmt.compensate.args) walkExpr(arg, origin, false);
    }
    if (stmt.k === "at" || stmt.k === "gateCall") for (const s of stmt.body) walkStmt(s, origin);
    if (stmt.k === "queueFull") for (const s of stmt.body) walkStmt(s, origin);
  };

  const origin = new Map<string, Origin>();
  for (const name of params) origin.set(name, "param");
  for (const stmt of effect.body) walkStmt(stmt, origin);

  const needs: QueueNeed[] = [];
  for (const name of scalars) needs.push({ level: 0, key: `0:${name}`, name, mode: "exclusive" });
  for (const name of effect.locks) needs.push({ level: 2, key: `2:${name}`, name, mode: "exclusive" });
  for (const [key, param] of rows) {
    const collection = key.slice(0, key.lastIndexOf(":"));
    needs.push({ level: 3, key: `3:${collection}:${param}`, name: collection, mode: "intent", param });
  }
  return { needs, missing, identities };
}

function originOf(e: SExpr, origin: Map<string, Origin>): Origin {
  if (e.k === "method" && e.recv.k === "name" && e.recv.n === "Id" && e.name === "new") return "fresh";
  if (e.k === "name" && origin.get(e.n) === "param") return "param";
  if (e.k === "name" && origin.get(e.n) === "fresh") return "fresh";
  return "other";
}

function indexParam(e: SExpr, origin: Map<string, Origin>): string | null {
  if (e.k === "name" && (origin.get(e.n) === "param" || e.n === "caller")) return e.n;
  return null;
}

function isCollection(prog: Program, name: string): boolean {
  return prog.shared.get(name)?.init.k === "list";
}

function checkMigrates(prog: Program) {
  const byRecord = new Map<string, Array<Item & { k: "migrate" }>>();
  for (const step of prog.migrates) {
    const list = byRecord.get(step.record) ?? [];
    list.push(step);
    byRecord.set(step.record, list);
  }
  for (const record of prog.records.values()) prog.version.set(record.name, 1);
  for (const [name, steps] of byRecord) {
    if (!prog.records.has(name)) fail(steps[0]!.span, `unknown record ${name}`);
    steps.sort((a, b) => a.from - b.from);
    let expect = 1;
    for (const step of steps) {
      if (step.from !== expect || step.to !== step.from + 1) fail(step.span, `migrate ${name} must step from ${expect} to ${expect + 1}`);
      expect = step.to;
    }
    prog.version.set(name, expect);
  }
}

function checkPersonal(prog: Program) {
  for (const record of prog.records.values()) {
    for (const field of record.fields) {
      if (field.personal && !record.fields.some((other) => other.name === field.personal)) {
        fail(record.span, `personal of ${field.personal} is not a field of ${record.name}`);
      }
    }
  }
  for (const effect of prog.effects.values()) {
    for (const param of effect.params) {
      if (!param.personal) continue;
      const known = param.personal === "caller" || effect.params.some((other) => other.name === param.personal);
      if (!known) fail(param.span, `personal of ${param.personal} is not known before the queues`);
    }
    const tainted = new Set(effect.params.filter((p) => p.personal).map((p) => p.name));
    const walk = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "let" && isTainted(stmt.expr, tainted, prog)) tainted.add(stmt.name);
        if (stmt.k === "result" && isTainted(stmt.expr, tainted, prog)) fail(stmt.span, "a personal value needs a personal field");
        if (stmt.k === "write" && isTainted(stmt.expr, tainted, prog)) checkPersonalWrite(stmt, tainted, prog);
        if (stmt.k === "if") {
          if (isTainted(stmt.cond, tainted, prog) && stmtsHave(stmt.then.concat(stmt.else), (s) => s.k === "reject" || s.k === "tell")) {
            fail(stmt.span, "a personal condition cannot reject or tell");
          }
          walk(stmt.then);
          walk(stmt.else);
        }
      }
    };
    walk(effect.body);
    checkDeclassify(effect, prog);
  }
}

function checkDeclassify(effect: Item & { k: "effect" }, prog: Program) {
  const folds = new Map<string, SExpr & { k: "fold" }>();
  const remember = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "let" && stmt.expr.k === "fold") folds.set(stmt.name, stmt.expr);
      if (stmt.k === "if") {
        remember(stmt.then);
        remember(stmt.else);
      }
    }
  };
  remember(effect.body);
  const visit = (expr: SExpr) => {
    if (expr.k === "declassify") {
      const fold = expr.expr.k === "fold" ? expr.expr : expr.expr.k === "name" ? folds.get(expr.expr.n) : undefined;
      if (!fold) fail(expr.span, "declassify needs a fold");
      if (fold.list.k !== "name" || !effect.locks.includes(fold.list.n)) fail(expr.span, "declassify fold must lock its collection");
      if (!mentionsPersonalField(fold.body, prog)) fail(expr.span, "declassify needs a personal aggregate");
      if (leaksRow(fold.body)) fail(expr.span, "declassify cannot publish a single row");
    }
    for (const child of childExprs(expr)) visit(child);
  };
  const walkExprStmts = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "let" || stmt.k === "write" || stmt.k === "allow" || stmt.k === "expect") visit(stmt.expr);
      if (stmt.k === "if") {
        visit(stmt.cond);
        walkExprStmts(stmt.then);
        walkExprStmts(stmt.else);
      }
    }
  };
  walkExprStmts(effect.body);
}

function mentionsPersonalField(expr: SExpr, prog: Program): boolean {
  if (expr.k === "field" && personalField(prog, expr.name)) return true;
  return childExprs(expr).some((child) => mentionsPersonalField(child, prog));
}

function leaksRow(expr: SExpr): boolean {
  if (expr.k === "field") return true;
  if (expr.k === "binop" && (expr.op === "==" || expr.op === "!=")) return true;
  if (expr.k === "if") return leaksRow(expr.then) || leaksRow(expr.else);
  return false;
}

function checkPersonalWrite(stmt: Stmt & { k: "write" }, tainted: Set<string>, prog: Program) {
  const shaped = stmt.expr.k === "record" || stmt.expr.k === "list";
  if (shaped) {
    checkShape(stmt.expr, tainted, prog);
    return;
  }
  const last = stmt.path.steps.at(-1);
  if (last?.k === "field" && personalField(prog, last.name)) return;
  fail(stmt.span, "a personal value needs a personal field");
}

function checkShape(e: SExpr, tainted: Set<string>, prog: Program) {
  if (e.k === "list") {
    for (const item of e.xs) checkShape(item, tainted, prog);
    return;
  }
  if (e.k !== "record") {
    if (isTainted(e, tainted, prog)) fail(e.span, "a personal value needs a personal field");
    return;
  }
  const record = prog.records.get(e.name);
  for (const field of e.fields) {
    const decl = record?.fields.find((item) => item.name === field.name);
    if (isTainted(field.value, tainted, prog) && !decl?.personal && field.value.k !== "record" && field.value.k !== "list") {
      fail(field.value.span, "a personal value needs a personal field");
    }
    if (field.value.k === "record" || field.value.k === "list") checkShape(field.value, tainted, prog);
  }
}

function isTainted(e: SExpr, names: Set<string>, prog: Program): boolean {
  switch (e.k) {
    case "name":
      return names.has(e.n);
    case "field":
      return personalField(prog, e.name) || isTainted(e.a, names, prog);
    case "unop":
      return isTainted(e.a, names, prog);
    case "binop":
      return isTainted(e.a, names, prog) || isTainted(e.b, names, prog);
    case "list":
      return e.xs.some((item) => isTainted(item, names, prog));
    case "record":
      return e.fields.some((field) => isTainted(field.value, names, prog));
    case "fold":
      return isTainted(e.list, names, prog) || isTainted(e.init, names, prog) || isTainted(e.body, names, prog);
    case "if":
      return isTainted(e.cond, names, prog) || isTainted(e.then, names, prog) || isTainted(e.else, names, prog);
    case "declassify":
      return false;
    case "map":
      return isTainted(e.list, names, prog) || isTainted(e.body, names, prog);
    case "some":
    case "is":
      return isTainted(e.k === "some" ? e.value : e.a, names, prog);
    default:
      return false;
  }
}

function personalField(prog: Program, name: string): boolean {
  for (const record of prog.records.values()) if (record.fields.some((field) => field.name === name && field.personal)) return true;
  return false;
}

function stmtsHave(stmts: Stmt[], pred: (stmt: Stmt) => boolean): boolean {
  for (const stmt of stmts) {
    if (pred(stmt)) return true;
    if (stmt.k === "if" && (stmtsHave(stmt.then, pred) || stmtsHave(stmt.else, pred))) return true;
  }
  return false;
}

function personalLocks(prog: Program, effect: Item & { k: "effect" }): QueueNeed[] {
  const needs: QueueNeed[] = [];
  const add = (param: string) => needs.push({ level: 1, key: `1:${param}`, name: param, mode: "exclusive", param });
  for (const param of effect.params) if (param.personal) add(param.personal);
  const walk = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "forget" && stmt.subject.k === "name") add(stmt.subject.n);
      if (stmt.k === "write") {
        const index = stmt.path.steps.find((step) => step.k === "index");
        const fieldStep = stmt.path.steps.find((step) => step.k === "field");
        const literal = stmt.expr.k === "record" ? prog.records.get(stmt.expr.name) : undefined;
        const marked = (fieldStep?.k === "field" && personalField(prog, fieldStep.name)) || literal?.fields.some((field) => field.personal);
        if (marked && index?.k === "index" && index.i.k === "name") add(index.i.n);
      }
      if (stmt.k === "if") {
        walk(stmt.then);
        walk(stmt.else);
      }
    }
  };
  walk(effect.body);
  return needs;
}

export type SchemaHeader = { records: { name: string; version: number; hash: string }[] };

export function schemaHeader(prog: Program): SchemaHeader {
  const records = [...prog.records.keys()].sort().map((name) => ({
    name,
    version: prog.version.get(name) ?? 1,
    hash: migrateHash(prog, name),
  }));
  return { records };
}

export function assertSchema(prog: Program, prior: SchemaHeader) {
  const header = schemaHeader(prog);
  for (const record of prior.records) {
    const current = header.records.find((item) => item.name === record.name);
    if (!current || current.version < record.version) throw new Error(`schema header does not match: missing ${record.name} version ${record.version}`);
    if (current.version === record.version && current.hash !== record.hash) throw new Error(`schema header does not match: ${record.name}`);
  }
}

function migrateHash(prog: Program, name: string): string {
  const steps = prog.migrates.filter((step) => step.record === name).sort((a, b) => a.from - b.from);
  if (steps.length === 0) return "";
  return hashText(steps.map((step) => JSON.stringify(step.body, (key, value) => (key === "span" ? undefined : typeof value === "bigint" ? value.toString() : value))).join("\n"));
}

function hashText(text: string): string {
  let hash = 5381;
  for (let i = 0; i < text.length; i++) hash = ((hash << 5) + hash + text.charCodeAt(i)) >>> 0;
  return hash.toString(16);
}
