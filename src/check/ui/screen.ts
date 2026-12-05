import { fail, type Span } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item } from "../../syntax/parser.ts";
import type { Ui } from "../../syntax/ui.ts";
import { FLOW_CAP, type Program } from "../program.ts";
import { walkExpr, walkUi } from "../walk.ts";
import { rejectIdNew } from "../expr.ts";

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
  checkInputs(screen.ui, prog);
  walkUi(screen.ui, (e) => {
    rejectIdNew(e);
    if ((e.k === "field" || (e.k === "name" && !own.has(e.n))) && hidden.has(e.k === "field" ? e.name : e.n)) {
      const shown = e.k === "field" ? e.name : e.n;
      fail(e.span, `${shown} is not in the views this screen sees`);
    }
    if (e.k === "name" && !own.has(e.n) && prog.flows.has(e.n)) seen(screen, prog.flows.get(e.n)!, e.span);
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

export function checkPresenceStore(prog: Program) {
  for (const effect of prog.effects.values()) {
    for (const stmt of effect.body) {
      if (stmt.k === "write" && stmt.path.root !== "") {
        const presenceNames = new Set<string>();
        for (const s of prog.screens.values()) {
          for (const p of s.presence) if (p.k === "presence") presenceNames.add(p.name);
        }
        if (presenceNames.has(stmt.path.root)) fail(stmt.span, "presence cannot be written into shared state");
      }
    }
  }
}

export function checkFlow(flow: Item & { k: "flow" }, prog: Program) {
  if (flow.limit > FLOW_CAP) fail(flow.span, `limit ${flow.limit} is above the server ceiling ${FLOW_CAP}`);
  if (!prog.shared.has(flow.collection)) fail(flow.span, `unknown collection ${flow.collection}`);
  const view = prog.views.get(flow.view);
  if (!view && prog.messages.has(flow.view)) fail(flow.span, `${flow.view} is a message, not a view`);
  if (!view) fail(flow.span, `unknown view ${flow.view}`);
  const record = prog.records.get(view.of);
  const fields = new Set(record?.fields.map((f) => f.name) ?? []);
  if (flow.sort && record && !fields.has(flow.sort)) fail(flow.span, `${flow.sort} is not a field of ${record.name}`);
  if (!flow.where || !record) return;
  const known = new Set<string>([...fields, ...flow.params.map((p) => p.name), "caller", "anyone", ...prog.shared.keys(), ...prog.tags.keys()]);
  walkExpr(flow.where, (e) => {
    if (e.k === "name" && !known.has(e.n)) fail(e.span, `${e.n} is not in scope for this flow`);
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
