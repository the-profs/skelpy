import { fail, type Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Ui } from "../../syntax/ui.ts";
import type { Item } from "../../syntax/parser.ts";
import { FLOW_CAP, type Program } from "../program.ts";
import { eachUi, freeNames, innerUis, mapChildExprs, mapUiExprs, walkExpr, walkUi } from "../walk.ts";
import { rejectIdNew } from "../expr.ts";
import { reachablePures } from "../effect/effects.ts";
import { pureReads } from "../pure.ts";

export function checkScreen(prog: Program, screen: Item & { k: "screen" }) {
  if (screen.markup) screen.sees = seenViews(prog, screen);
  const hidden = hiddenFields(screen, prog);
  // A bare name that the screen binds itself is not a read of a hidden field.
  const own = new Set<string>([...screen.params.map((p) => p.name), ...[...screen.locals, ...screen.presence, ...(screen.own ?? [])].flatMap((s) => (s.k === "local" || s.k === "presence" || s.k === "own" ? [s.name] : []))]);
  // What the window itself holds, without the rows of its loops.
  const window = new Set(own);
  loopNames(screen.ui, own);
  for (const local of [...screen.locals, ...screen.presence, ...(screen.own ?? [])]) {
    if (local.k === "local" || local.k === "presence" || local.k === "own") walkExpr(local.expr, (e) => rejectIdNew(e));
  }
  if (screen.allow) walkExpr(screen.allow, (e) => rejectIdNew(e));
  checkFors(screen.ui, prog, screen);
  // A total is the server's, so the flow it counts is not sent for it.
  totals(prog, screen, own, window);
  prog.reads.set(screen.name, screenReads(prog, screen));
  checkInputs(screen.ui, prog);
  walkUi(screen.ui, (e) => {
    rejectIdNew(e);
    if ((e.k === "field" || (e.k === "name" && !own.has(e.n))) && hidden.has(e.k === "field" ? e.name : e.n)) {
      const shown = e.k === "field" ? e.name : e.n;
      fail(e.span, `${shown} is not in the views this screen sees`);
    }
    if (e.k === "name" && !own.has(e.n) && prog.flows.has(e.n)) seen(screen, prog.flows.get(e.n)!, e.span);
    // A window is never sent a collection, only the rows a flow gives it, so a screen that reads one directly or
    // through a pure would read nothing there.
    if (e.k === "name" && !own.has(e.n) && isCollection(prog, e.n)) {
      fail(e.span, `${e.n} is a collection, and a screen reads its rows through a flow`, `flow ... (${e.n}) of a view, or a total that an effect keeps in a shared value`);
    }
    if (e.k === "call" && prog.pures.has(e.name)) {
      const read = [...pureReads(prog, e.name)].find((name) => isCollection(prog, name));
      if (read) fail(e.span, `${e.name} reads ${read}, a collection, and a screen reads its rows through a flow`, `pass the pure the rows of a flow, or keep a total that an effect writes`);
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

function isCollection(prog: Program, name: string): boolean {
  return prog.shared.get(name)?.init.k === "list";
}

export function checkFlow(flow: Item & { k: "flow" }, prog: Program) {
  if (flow.limit > FLOW_CAP) fail(flow.span, `limit ${flow.limit} is above the server ceiling ${FLOW_CAP}`);
  if (!prog.shared.has(flow.collection)) fail(flow.span, `unknown collection ${flow.collection}`);
  const view = prog.views.get(flow.view);
  if (!view && prog.messages.has(flow.view)) fail(flow.span, `${flow.view} is a message, not a view`);
  if (!view) fail(flow.span, `unknown view ${flow.view}`);
  const record = prog.records.get(view.of);
  const fields = new Set(record?.fields.map((f) => f.name) ?? []);
  // A window learns which rows it is sent and in what order, so `where` and `sort` read what the view shows and
  // nothing it hides. A filter on hidden data is an effect's, behind its `allow`.
  const shown = new Set(view.fields);
  // A field read from a replica is a copy that may be old, and which rows a window gets is not decided by one.
  const copied = new Set(view.lookups.map((lookup) => lookup.name));
  const old = (name: string) => fail(flow.span, `${name} is read from a copy that may be old, and a flow does not filter or sort by it`, "filter and sort by a field of the row");
  if (flow.sort && copied.has(flow.sort)) old(flow.sort);
  // A field that reaches only its owner is empty for the others, who would learn something of it from the rows.
  const owned = new Map(view.owned.map((item) => [item.name, item.to]));
  const mine = (name: string) => fail(flow.span, `${name} reaches only the window of ${owned.get(name)}, and which rows a window gets, and their order, would tell the others something of it`, "filter and sort by a field every window sees");
  if (flow.sort && owned.has(flow.sort)) mine(flow.sort);
  if (flow.where) walkExpr(flow.where, (e) => {
    if (e.k === "name" && owned.has(e.n) && !flow.params.some((p) => p.name === e.n)) mine(e.n);
  });
  if (flow.where) walkExpr(flow.where, (e) => {
    if (e.k === "name" && copied.has(e.n) && !fields.has(e.n) && !flow.params.some((p) => p.name === e.n)) old(e.n);
  });
  if (flow.sort && record && !fields.has(flow.sort)) fail(flow.span, `${flow.sort} is not a field of ${record.name}`);
  if (flow.sort && !shown.has(flow.sort)) fail(flow.span, `${flow.sort} is not in view ${view.name}, and a flow sorts by what its view shows`);
  // A personal field is sealed for every window but its subject's, and which rows a window gets, and their order,
  // would tell the others what it holds: a flow neither filters nor sorts by one.
  const personal = new Set(record?.fields.filter((f) => f.personal).map((f) => f.name) ?? []);
  if (flow.sort && personal.has(flow.sort)) fail(flow.span, `${flow.sort} is personal, and the order of the rows would tell every window something of it`, "sort by a field that is not personal");
  if (flow.where) {
    walkExpr(flow.where, (e) => {
      if (e.k === "name" && personal.has(e.n) && !flow.params.some((p) => p.name === e.n)) fail(flow.span, `${e.n} is personal, and which rows a window gets would tell it something of it`, "filter by a field that is not personal, or in an effect behind its allow");
    });
  }
  if (!flow.where || !record) return;
  const known = new Set<string>([...fields, ...flow.params.map((p) => p.name), "caller", "anyone", ...prog.shared.keys(), ...prog.tags.keys()]);
  // `owner == caller` is the one thing a hidden field may say: which rows are the caller's own, which it knows.
  const own = new WeakSet<SExpr>();
  walkExpr(flow.where, (e) => {
    if (e.k !== "binop" || e.op !== "==") return;
    if (e.b.k === "name" && e.b.n === "caller") own.add(e.a);
    if (e.a.k === "name" && e.a.n === "caller") own.add(e.b);
  });
  walkExpr(flow.where, (e) => {
    if (e.k === "name" && !known.has(e.n)) fail(e.span, `${e.n} is not in scope for this flow`);
    if (e.k === "name" && fields.has(e.n) && !shown.has(e.n) && !own.has(e) && !flow.params.some((p) => p.name === e.n)) {
      fail(e.span, `${e.n} is not in view ${view.name}, and a flow filters by what its view shows`, "a filter on what the view hides belongs to an effect, behind its allow");
    }
  });
}

function loopNames(ui: Ui[], into: Set<string>) {
  eachUi(ui, (node) => {
    if (node.k === "for") into.add(node.item);
  });
}

function checkFors(ui: Ui[], prog: Program, screen: Item & { k: "screen" }) {
  eachUi(ui, (node) => {
    if (node.k !== "for") return;
    if (node.source) {
      if (!presenceRoot(node.source)) fail(node.span, "a for over presence reads presence.name");
      return;
    }
    const flow = prog.flows.get(node.flow);
    if (!flow) {
      if (prog.shared.has(node.flow)) fail(node.span, `for over ${node.flow} needs a flow`);
      fail(node.span, `unknown flow ${node.flow}`);
    }
    if (node.args.length !== flow.params.length) fail(node.span, `flow ${flow.name} takes ${flow.params.length} arguments`);
    seen(screen, flow, node.span);
  });
}

// The views a screen of a `.skyview` sees: those of the flows its template reads, in a `for`, a total, or a name. The
// template says what it reads, and a view's `allow` says who may read it, so `sees` is not written.
function seenViews(prog: Program, screen: Item & { k: "screen" }): string[] {
  const out = new Set<string>();
  const bound = new Set<string>([...screen.params.map((p) => p.name), ...[...screen.locals, ...screen.presence].flatMap((s) => (s.k === "local" || s.k === "presence" ? [s.name] : []))]);
  eachUi(screen.ui, (node) => {
    if (node.k === "for" && !node.source && prog.flows.has(node.flow)) out.add(prog.flows.get(node.flow)!.view);
  });
  walkUi(screen.ui, (e) => {
    if (e.k === "name" && !bound.has(e.n) && prog.flows.has(e.n)) out.add(prog.flows.get(e.n)!.view);
  });
  return [...out];
}

// A screen sees a flow's rows only through a view that it names in `sees`.
function seen(screen: Item & { k: "screen" }, flow: Item & { k: "flow" }, span: Span) {
  if (!screen.sees.includes(flow.view)) {
    fail(span, `screen ${screen.name} reads flow ${flow.name}, whose view ${flow.view} it does not see`, `screen ${screen.name} sees ${[...screen.sees, flow.view].join(", ")}`);
  }
}

function presenceRoot(expr: SExpr): boolean {
  if (expr.k === "name") return expr.n === "presence";
  if (expr.k === "field") return presenceRoot(expr.a);
  return false;
}

function checkInputs(ui: Ui[], prog: Program) {
  eachUi(ui, (node) => {
    if (node.k === "input" && node.check) {
      if (!prog.pures.has(node.check)) fail(node.span, `unknown pure ${node.check}`);
      if (prog.pureKind.get(node.check) === "server") fail(node.span, `check ${node.check} reads data the screen does not have`);
      // The pure is asked about what has been typed, so it takes that text, or nothing.
      const pure = prog.pures.get(node.check)!;
      if (pure.params.length > 1 || (pure.params[0] && pure.params[0].type.name !== "Text")) fail(node.span, `check ${node.check} takes the Text that was typed, or nothing`);
    }
  });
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

// What a screen reads of the server's state: the flows it names, the shared names in what it shows and in the
// actions it sends, and the shared names that the pures it runs read. Of a shared record that it reads only
// as `config.fee`, it reads those fields. The surface sends a window this, so a value that no screen reads,
// such as a code that an `allow` compares with, never reaches one.
// `count(open_orders) { o in true where o.paid }` on a screen: a sum, a count, or a mean of a flow is worked out on the
// server over every row of the flow that the window may see, and not only those in its window, and the window
// receives the one value and none of the rows. The node becomes a name the server fills. What it reads of a row is
// what the view shows and nothing personal, since the rows it counts are not all the window's own; and the rest of
// what it reads is the window's: its parameters, its locals, the shared names, and the caller, and not a row of a
// `for` around it, which the server does not walk.
function totals(prog: Program, screen: Item & { k: "screen" }, own: Set<string>, window: Set<string>) {
  let count = 0;
  const total = (e: SExpr): SExpr => {
    if (e.k === "map" && (e.agg === "sum" || e.agg === "count" || e.agg === "mean") && e.list.k === "name" && !own.has(e.list.n) && prog.flows.has(e.list.n)) {
      const flow = prog.flows.get(e.list.n)!;
      seen(screen, flow, e.list.span);
      checkTotal(prog, flow, e, window);
      const name = `${flow.name}#${screen.name}.${++count}`;
      prog.totals.set(name, { name, screen: screen.name, flow: flow.name, expr: e });
      return { k: "name", n: name, span: e.span };
    }
    return mapChildExprs(e, total);
  };
  const visit = (ui: Ui[]) => {
    for (const node of ui) {
      mapUiExprs(node, total);
      for (const block of innerUis(node)) visit(block);
    }
  };
  visit(screen.ui);
}

function checkTotal(prog: Program, flow: Item & { k: "flow" }, e: SExpr & { k: "map" }, window: Set<string>) {
  const what = `${e.agg} of ${flow.name}`;
  if (flow.params.length) fail(e.span, `a ${what} is worked out for the window, and ${flow.name} takes parameters`, "a flow without parameters reads the screen's own names in its where");
  const view = prog.views.get(flow.view);
  const record = view ? prog.records.get(view.of) : undefined;
  if (!view || !record) return;
  const shown = new Set([...view.fields, ...view.lookups.map((lookup) => lookup.name)]);
  const personal = new Set(record.fields.filter((field) => field.personal).map((field) => field.name));
  const parts = [e.body, ...(e.where ? [e.where] : [])];
  const fielded = new WeakSet<SExpr>();
  const bound = new Set<string>([e.item]);
  for (const part of parts) {
    walkExpr(part, (node) => {
      if (node.k === "is" && node.pattern.k === "some" && node.pattern.name) bound.add(node.pattern.name);
      if (node.k !== "field" || node.a.k !== "name" || node.a.n !== e.item) return;
      fielded.add(node.a);
      if (!shown.has(node.name)) fail(node.span, `${node.name} is not in view ${view.name}, and a ${what} reads what the view shows`);
      if (personal.has(node.name)) fail(node.span, `${node.name} is personal, and a ${what} would tell the window something of rows that are not its own`, "count a field that is not personal, or publish it with declassify in an effect");
      const owner = view.owned.find((item) => item.name === node.name);
      if (owner) fail(node.span, `${node.name} reaches only the window of ${owner.to}, and a ${what} would tell the window something of rows that are not its own`);
    });
    walkExpr(part, (node) => {
      if (node.k === "name" && node.n === e.item && !fielded.has(node)) fail(node.span, `a ${what} reads the fields of ${e.item}, and not the whole row`, `${e.item}.field`);
    });
  }
  for (const part of parts) {
    for (const name of freeNames(part, bound)) {
      const known = window.has(name) || name === "caller" || prog.shared.has(name) || prog.tags.has(name);
      if (!known) fail(e.span, `a ${what} is worked out on the server for the window, and ${name} is not the window's`, "read the screen's parameters, its locals, and the shared values, and not a row of a for around it");
    }
  }
}

export function screenReads(prog: Program, screen: Item & { k: "screen" }): Map<string, Set<string> | null> {
  const reads = new Map<string, Set<string> | null>();
  const whole = (name: string) => reads.set(name, null);
  const part = (name: string, field: string) => {
    const known = reads.get(name);
    if (known === null) return;
    reads.set(name, new Set([...(known ?? []), field]));
  };
  const covered = new WeakSet<SExpr>();
  const names: (SExpr & { k: "name" })[] = [];
  walkUi(screen.ui, (e) => {
    if (e.k === "field" && e.a.k === "name" && prog.shared.has(e.a.n)) {
      covered.add(e.a);
      part(e.a.n, e.name);
    }
    if (e.k === "name") names.push(e);
  });
  for (const e of names) if (!covered.has(e) && (prog.shared.has(e.n) || prog.flows.has(e.n))) whole(e.n);
  eachUi(screen.ui, (node) => {
    if (node.k === "for" && !node.source) whole(node.flow);
  });
  for (const pure of reachablePures(prog, screen)) for (const name of pureReads(prog, pure)) whole(name);
  return reads;
}
