import { fail, type Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Ui } from "../../syntax/ui.ts";
import { FLOW_CAP, type Program } from "../program.ts";
import { walkExpr, walkUi } from "../walk.ts";
import { rejectIdNew } from "../expr.ts";
import { reachablePures } from "../effect/effects.ts";
import { pureReads } from "../pure.ts";

export function checkScreen(prog: Program, screen: Item & { k: "screen" }) {
  const hidden = hiddenFields(screen, prog);
  // A bare name that the screen binds itself is not a read of a hidden field.
  const own = new Set<string>([...screen.params.map((p) => p.name), ...[...screen.locals, ...screen.presence].flatMap((s) => (s.k === "local" || s.k === "presence" ? [s.name] : []))]);
  loopNames(screen.ui, own);
  for (const local of [...screen.locals, ...screen.presence]) {
    if (local.k === "local" || local.k === "presence") walkExpr(local.expr, (e) => rejectIdNew(e));
  }
  if (screen.allow) walkExpr(screen.allow, (e) => rejectIdNew(e));
  checkFors(screen.ui, prog, screen);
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
  for (const node of ui) {
    if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") loopNames(node.children, into);
    if (node.k === "if") {
      loopNames(node.then, into);
      loopNames(node.else, into);
    }
    if (node.k === "for") {
      into.add(node.item);
      loopNames(node.children, into);
    }
  }
}

function checkFors(ui: Ui[], prog: Program, screen: Item & { k: "screen" }) {
  for (const node of ui) {
    if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") checkFors(node.children, prog, screen);
    if (node.k === "if") {
      checkFors(node.then, prog, screen);
      checkFors(node.else, prog, screen);
    }
    if (node.k === "for") {
      if (node.source) {
        if (!presenceRoot(node.source)) fail(node.span, "a for over presence reads presence.name");
        checkFors(node.children, prog, screen);
        continue;
      }
      const flow = prog.flows.get(node.flow);
      if (!flow) {
        if (prog.shared.has(node.flow)) fail(node.span, `for over ${node.flow} needs a flow`);
        fail(node.span, `unknown flow ${node.flow}`);
      }
      if (node.args.length !== flow.params.length) fail(node.span, `flow ${flow.name} takes ${flow.params.length} arguments`);
      seen(screen, flow, node.span);
      checkFors(node.children, prog, screen);
    }
  }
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
      // The pure is asked about what has been typed, so it takes that text, or nothing.
      const pure = prog.pures.get(node.check)!;
      if (pure.params.length > 1 || (pure.params[0] && pure.params[0].type.name !== "Text")) fail(node.span, `check ${node.check} takes the Text that was typed, or nothing`);
    }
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

// What a screen reads of the server's state: the flows it names, the shared names in what it shows and in the
// actions it sends, and the shared names that the pures it runs read. Of a shared record that it reads only
// as `config.fee`, it reads those fields. The surface sends a window this, so a value that no screen reads,
// such as a code that an `allow` compares with, never reaches one.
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
  const flows = (ui: Ui[]) => {
    for (const node of ui) {
      if (node.k === "for" && !node.source) whole(node.flow);
      if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer" || node.k === "for") flows(node.children);
      if (node.k === "if") {
        flows(node.then);
        flows(node.else);
      }
    }
  };
  flows(screen.ui);
  for (const pure of reachablePures(prog, screen)) for (const name of pureReads(prog, pure)) whole(name);
  return reads;
}
