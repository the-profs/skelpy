import { fail } from "../errors/errors.ts";
import type { SExpr, SType } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import type { Program, QueueNeed } from "./program.ts";
import type { Ty } from "./types.ts";
import { anyStmt, childExprs, conjuncts, eachStmt, freeNames, innerBlocks, mentionsField, walkExpr, walkStmts } from "./walk.ts";
import { showExpr, showType } from "../syntax/show.ts";

// What is personal is a field of a record, and a value of a record that holds one carries it. The type checker
// writes on each field it reads the record it is read from, so this pass runs after it and asks the record.

// Whether the field `name` of the record `rec` is personal. Where the checker could not know the record (a
// value of no known kind, as a field of an older record in a migrate), any record that declares a personal
// field of that name counts, so that what is not known is taken as personal where that is the careful side.
export function personalAccess(prog: Program, rec: string | undefined, name: string): boolean {
  const known = personalOf(prog, rec, name);
  if (known !== null) return known;
  for (const record of prog.records.values()) if (record.fields.some((field) => field.name === name && field.personal)) return true;
  return false;
}

// The same, null where the record is not known: a write is accepted into a personal field only when it is known to be one.
function personalOf(prog: Program, rec: string | undefined, name: string): boolean | null {
  const record = rec === undefined ? undefined : prog.records.get(rec);
  if (!record) return null;
  return record.fields.some((field) => field.name === name && !!field.personal);
}

function personalRead(prog: Program, e: SExpr & { k: "field" }): boolean {
  return personalAccess(prog, e.rec, e.name);
}

// Whether a value of this kind holds a personal field somewhere inside it.
export function carriesPersonal(prog: Program, ty: Ty | undefined): boolean {
  if (!ty) return false;
  if (ty.k === "list" || ty.k === "opt") return carriesPersonal(prog, ty.of);
  return ty.k === "rec" && recordCarries(prog, ty.name, new Set());
}

function recordCarries(prog: Program, name: string, seen: Set<string>): boolean {
  if (seen.has(name)) return false;
  seen.add(name);
  const record = prog.records.get(name);
  if (!record) return false;
  return record.fields.some((field) => !!field.personal || typeCarries(prog, field.type, seen));
}

function typeCarries(prog: Program, type: SType, seen: Set<string>): boolean {
  if (prog.records.has(type.name) && recordCarries(prog, type.name, seen)) return true;
  return type.arg ? typeCarries(prog, type.arg, seen) : false;
}

export function checkPersonal(prog: Program) {
  checkViewAllows(prog);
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
      // What a person types is theirs. Only the operator files a value as someone else's, and the clock one that a
      // message brings, which the effect that sent it filed under the same person (below).
      if (param.personal !== "caller" && !allowsOnly(effect, "operator") && !allowsOnly(effect, "clock")) {
        fail(param.span, `${param.name} would be ${param.personal}'s, and what a caller sends is the caller's`, `write personal ${param.name} of caller, or allow caller == operator to enter someone's data`);
      }
    }
    // An `allow` answers the caller with `ok` or `forbidden`, so it cannot depend on another person's value.
    const others = new Set(effect.params.filter((p) => p.personal && p.personal !== "caller").map((p) => p.name));
    for (const stmt of effect.body) {
      if (stmt.k === "allow" && isTainted(stmt.expr, others, prog)) {
        fail(stmt.span, "an allow cannot read a personal value", "an allow answers the caller; read the row's owner, such as held.id == caller, and not what is personal");
      }
    }
    const tainted = new Set(effect.params.filter((p) => p.personal).map((p) => p.name));
    // What is personal and not the caller's own: another person's parameter, a personal field of a row, and what is
    // made from them. A refusal goes to the caller, so a condition on what the caller sent as their own may refuse.
    const foreign = new Set(effect.params.filter((p) => p.personal && p.personal !== "caller").map((p) => p.name));
    const walk = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "let" && isTainted(stmt.expr, tainted, prog)) tainted.add(stmt.name);
        if (stmt.k === "let" && isTainted(stmt.expr, foreign, prog)) foreign.add(stmt.name);
        // Each item of a personal list is as personal as the list.
        if (stmt.k === "for" && isTainted(stmt.list, tainted, prog)) tainted.add(stmt.item);
        if (stmt.k === "for" && isTainted(stmt.list, foreign, prog)) foreign.add(stmt.item);
        if (stmt.k === "result" && isTainted(stmt.expr, tainted, prog)) fail(stmt.span, "a personal value needs a personal field");
        if (stmt.k === "write" && isTainted(stmt.expr, tainted, prog)) checkPersonalWrite(stmt, tainted, prog);
        if (stmt.k === "after" || stmt.k === "stop" || stmt.k === "tell" || stmt.k === "call") {
          const args = stmt.k === "after" ? [...stmt.args, ...(stmt.then?.args ?? []), ...(stmt.compensate?.args ?? []), ...(stmt.key ? [stmt.key] : [])] : stmt.args;
          const sends: [string, SExpr[]][] = stmt.k === "after"
            ? [[stmt.exec ? "" : stmt.name, stmt.args], ...(stmt.then ? [[stmt.then.name, stmt.then.args] as [string, SExpr[]]] : []), ...(stmt.compensate ? [[stmt.compensate.name, stmt.compensate.args] as [string, SExpr[]]] : [])]
            : stmt.k === "call" ? [[stmt.name, stmt.args]] : [];
          for (const arg of args) {
            if (!isTainted(arg, tainted, prog)) continue;
            // `forget` clears the log and the state, and could not reach a row of another database.
            if (stmt.k === "after" && stmt.exec) fail(arg.span, "a personal value is not written to a database, where forget could not clear it", "write the person's Id, and keep what is personal in the program's state");
            // A message or a call may carry it to an effect that files it under the same person.
            const sent = sends.find(([, given]) => given.includes(arg));
            if (sent && filedAsSame(prog, effect, sent[0], sent[1], arg, stmt.k === "after")) continue;
            fail(stmt.span, "a personal value needs a personal field", sent ? `the effect it goes to takes it as personal ... of a parameter, given ${subjectOf(prog, effect, arg) ? showExpr(subjectOf(prog, effect, arg)!) : "the person it belongs to"} here` : undefined);
          }
        }
        // A window keeps what it is given, so a personal value, or a record that holds one, does not reach it by
        // `=` or a `tell`: it reaches a window through a view or a message, which seal it for anyone else.
        // What a refusal says is read by whoever called, so it does not show a personal value.
        if (stmt.k === "reject" && isTainted(stmt.text, tainted, prog)) {
          fail(stmt.text.span, "a refusal cannot show a personal value", "say what is wrong without the value");
        }
        if (stmt.k === "assign" || stmt.k === "tell") {
          const given = stmt.k === "assign" ? [stmt.expr] : stmt.args;
          for (const value of given) {
            if (isTainted(value, tainted, prog) || carriesPersonal(prog, prog.types.get(value))) {
              fail(value.span, `a personal value cannot be given to a window by ${stmt.k === "assign" ? "=" : "tell"}`, "show it through a view, which only its subject sees whole");
            }
          }
        }
        if (stmt.k === "if") {
          const branches = stmt.then.concat(stmt.else);
          if (isTainted(stmt.cond, foreign, prog) && anyStmt(branches, (s) => s.k === "reject" || s.k === "tell")) {
            fail(stmt.span, "a personal condition cannot reject or tell");
          }
          if (isTainted(stmt.cond, tainted, prog) && anyStmt(branches, (s) => s.k === "tell")) {
            fail(stmt.span, "a personal condition cannot tell");
          }
        }
        for (const block of innerBlocks(stmt)) walk(block);
      }
    };
    walk(effect.body);
    checkSentAsPersonal(prog, effect);
    checkDeclassify(effect, prog);
  }
}

// What a caller sends is kept in the log as it came, and `forget` clears in the log only what is marked as a
// person's. A parameter that is not personal and whose value a write puts in a personal field is filed by that
// write: the checker names it on the write, and the server marks it in the log as the person's whose field it is.
// One sent on to a personal parameter of another effect is refused: it is the caller's, and is taken as personal.
function checkSentAsPersonal(prog: Program, effect: Item & { k: "effect" }) {
  const params = new Set(effect.params.filter((p) => !p.personal && !p.secret).map((p) => p.name));
  // The parameters each name is made from, and those a `let` puts in a personal field of a record it makes.
  const origins = new Map<string, Set<string>>();
  const flows = new Map<string, Set<string>>();
  for (const name of params) origins.set(name, new Set([name]));
  const from = (e: SExpr): Set<string> => new Set(freeNames(e).flatMap((name) => [...(origins.get(name) ?? [])]));
  // The parameters that reach a personal field of a record made in `e`, or of a value a `let` made so.
  const personalFlow = (e: SExpr): Set<string> => {
    const out = new Set<string>();
    const add = (more: Iterable<string>) => {
      for (const name of more) out.add(name);
    };
    if (e.k === "record") {
      const record = prog.records.get(e.name);
      for (const field of e.fields) {
        const personal = record?.fields.find((item) => item.name === field.name)?.personal;
        add(personal ? from(field.value) : personalFlow(field.value));
      }
    } else if (e.k === "name") add(flows.get(e.n) ?? []);
    else if (e.k === "list" || e.k === "some" || e.k === "if") for (const child of childExprs(e)) add(personalFlow(child));
    return out;
  };
  eachStmt(effect.body, (stmt) => {
    if (stmt.k === "for") {
      const made = from(stmt.list);
      if (made.size) origins.set(stmt.item, made);
    }
    if (stmt.k === "let") {
      const made = from(stmt.expr);
      if (made.size) origins.set(stmt.name, made);
      const flow = personalFlow(stmt.expr);
      if (flow.size) flows.set(stmt.name, flow);
    }
    if (stmt.k === "write") {
      const last = stmt.path.steps.at(-1);
      const files = last?.k === "field" && personalOf(prog, last.rec, last.name) ? from(stmt.expr) : personalFlow(stmt.expr);
      if (files.size) stmt.files = [...files];
    }
    if (stmt.k === "after" || stmt.k === "call") {
      const sends: [string, SExpr[]][] = stmt.k === "call" ? [[stmt.name, stmt.args]] : [[stmt.exec ? "" : stmt.name, stmt.args], ...(stmt.then ? [[stmt.then.name, stmt.then.args] as [string, SExpr[]]] : []), ...(stmt.compensate ? [[stmt.compensate.name, stmt.compensate.args] as [string, SExpr[]]] : [])];
      for (const [target, given] of sends) {
        const taking = prog.effects.get(target)?.params.filter((p) => !p.secret) ?? [];
        given.forEach((arg, i) => {
          const name = [...from(arg)][0];
          if (!name || !taking[i]?.personal) return;
          const param = effect.params.find((p) => p.name === name);
          fail(arg.span, `${name} is sent on as personal, and the log keeps it as the caller sent it, where forget cannot clear it`, `take it as personal: personal ${name} of caller: ${showType(param?.type ?? { name: "Text", span: arg.span })}`, param ? [{ span: param.span, old: name, text: `personal ${name} of caller` }] : undefined);
        });
      }
    }
  });
}

// Whose a personal value is, as an expression of the effect that holds it: a parameter `personal note of who`
// is `who`'s (`caller` for `of caller`), and a personal field of a row, `held.name`, is the row's subject,
// `held.owner`. Null when it cannot be said.
function subjectOf(prog: Program, effect: Item & { k: "effect" }, arg: SExpr): SExpr | null {
  if (arg.k === "name") {
    const param = effect.params.find((p) => p.name === arg.n && p.personal);
    if (!param?.personal) return null;
    return { k: "name", n: param.personal, span: arg.span };
  }
  if (arg.k === "field" && arg.rec) {
    const field = prog.records.get(arg.rec)?.fields.find((f) => f.name === arg.name);
    if (!field?.personal) return null;
    return { ...arg, name: field.personal };
  }
  return null;
}

// Whether the effect called files the value under the person it belongs to: its parameter in that place is
// `personal x of p`, and the argument given for `p` is the value's subject. A message runs as the clock, so
// `of caller` there would be the clock's.
function filedAsSame(prog: Program, effect: Item & { k: "effect" }, name: string, given: SExpr[], arg: SExpr, message: boolean): boolean {
  const callee = prog.effects.get(name);
  const subject = subjectOf(prog, effect, arg);
  if (!callee || !subject) return false;
  const params = callee.params.filter((p) => !p.secret);
  const param = params[given.indexOf(arg)];
  if (!param?.personal) return false;
  if (param.personal === "caller") return !message && showExpr(subject) === "caller";
  const at = params.findIndex((p) => p.name === param.personal);
  const of = given[at];
  return !!of && showExpr(of) === showExpr(subject);
}

// Whether the effect's `allow` holds only for the clock or only for the operator: one of its conjuncts is
// `caller == clock`, or `caller == operator`.
function allowsOnly(effect: Item & { k: "effect" }, who: "clock" | "operator"): boolean {
  const allow = effect.body.find((stmt) => stmt.k === "allow");
  if (allow?.k !== "allow") return false;
  return conjuncts(allow.expr).some((e) => {
    if (e.k !== "binop" || e.op !== "==") return false;
    const names = [e.a, e.b].map((side) => (side.k === "name" ? side.n : ""));
    return names.includes("caller") && names.includes(who);
  });
}

// What `declassify` publishes is a `sum` or a `count` over a collection the effect locks: the language adds
// it up, so each row adds to it alone and no body can pick one row's value out of the rest. How many rows went
// into it, and how it differs from what was published before, the runtime holds (world.ts).
function checkDeclassify(effect: Item & { k: "effect" }, prog: Program) {
  const sums = new Map<string, SExpr & { k: "map" }>();
  const remember = (stmts: Stmt[]) => {
    for (const stmt of stmts) {
      if (stmt.k === "let" && stmt.expr.k === "map" && stmt.expr.agg) sums.set(stmt.name, stmt.expr);
      for (const block of innerBlocks(stmt)) remember(block);
    }
  };
  remember(effect.body);
  const visit = (expr: SExpr) => {
    if (expr.k !== "declassify") return;
    const inner = expr.expr;
    const found = inner.k === "map" && inner.agg ? inner : inner.k === "name" ? sums.get(inner.n) : undefined;
    // A first or a last is one row, one person's, and not something of many.
    const total = found && (found.agg === "sum" || found.agg === "count" || found.agg === "mean") ? found : undefined;
    if (!total) fail(expr.span, "declassify publishes a sum, a count, or a mean", "declassify(sum(customers, 0 eur) { c in c.spent })");
    if (total.list.k !== "name" || !effect.locks.includes(total.list.n)) fail(expr.span, "declassify adds up a collection that the effect locks", `effect ${effect.name}() locks ${total.list.k === "name" ? total.list.n : "rows"}`);
    if (!mentionsPersonalField(total.body, prog) && !(total.where && mentionsPersonalField(total.where, prog))) fail(expr.span, "declassify needs a personal aggregate");
    // The runtime is given the aggregate itself, so what it counts is what this line publishes.
    (expr as { expr: SExpr }).expr = total;
  };
  walkStmts(effect.body, visit);
}

function mentionsPersonalField(expr: SExpr, prog: Program): boolean {
  return mentionsField(expr, (field) => personalRead(prog, field));
}

// Who may see a row is not decided by what is personal in it, since the answer is seen by whoever asks. In the
// allow of a view or a message the row's fields are names, and a field read from a value is read by its record.
function checkViewAllows(prog: Program) {
  for (const item of [...prog.views.values(), ...prog.messages.values()]) {
    const record = prog.records.get(item.of);
    if (!record || !item.allow) continue;
    const personal = new Set(record.fields.filter((field) => field.personal).map((field) => field.name));
    walkExpr(item.allow, (e) => {
      const name = e.k === "name" ? e.n : e.k === "field" ? e.name : "";
      const reads = e.k === "name" ? personal.has(e.n) : e.k === "field" ? personalRead(prog, e) : false;
      if (reads || (e.k === "binop" && comparesPersonal(prog, e))) {
        fail(e.span, `the allow of ${item.name} reads ${name || "a value that holds something personal"}, which is personal`, "decide who may see a row by its owner, such as owner == caller");
      }
    });
  }
}

// Two values compared whole are compared in everything they hold, a personal field too.
function comparesPersonal(prog: Program, e: SExpr & { k: "binop" }): boolean {
  if (e.op !== "==" && e.op !== "!=") return false;
  return carriesPersonal(prog, prog.types.get(e.a)) || carriesPersonal(prog, prog.types.get(e.b));
}

function checkPersonalWrite(stmt: Stmt & { k: "write" }, tainted: Set<string>, prog: Program) {
  const shaped = stmt.expr.k === "record" || stmt.expr.k === "list";
  if (shaped) {
    checkShape(stmt.expr, tainted, prog);
    return;
  }
  const last = stmt.path.steps.at(-1);
  if (last?.k === "field" && personalOf(prog, last.rec, last.name)) return;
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

// Whether an expression may give a personal value. A call to a pure gives one when an argument is one, and when the
// pure reads a personal field itself, from a row it is given or from shared state, through the pures it calls.
function isTainted(e: SExpr, names: Set<string>, prog: Program, calling = new Set<string>()): boolean {
  if (e.k === "declassify") return false;
  if (e.k === "name") return names.has(e.n);
  if (e.k === "field") return personalRead(prog, e) || isTainted(e.a, names, prog, calling);
  if (e.k === "binop" && comparesPersonal(prog, e)) return true;
  if ((e.k === "call" || e.k === "preview") && pureGivesPersonal(prog, e.name, calling)) return true;
  return childExprs(e).some((child) => isTainted(child, names, prog, calling));
}

function pureGivesPersonal(prog: Program, name: string, calling: Set<string>): boolean {
  const pure = prog.pures.get(name);
  if (!pure || calling.has(name)) return false;
  calling.add(name);
  try {
    return isTainted(pure.body, new Set(), prog, calling);
  } finally {
    calling.delete(name);
  }
}

export function personalLocks(prog: Program, effect: Item & { k: "effect" }): QueueNeed[] {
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
        const marked = (fieldStep?.k === "field" && personalAccess(prog, fieldStep.rec, fieldStep.name)) || literal?.fields.some((field) => field.personal);
        if (marked && index?.k === "index" && index.i.k === "name") add(index.i.n);
      }
      for (const block of innerBlocks(stmt)) walk(block);
    }
  };
  walk(effect.body);
  return needs;
}

// `note to author` in a view: the field reaches the window of the person the row's `author` names, and every other
// window receives it empty, so a screen reads it as an Option. A personal field already reaches only its subject.
// Which rows a window gets, their order, and a total would tell the others something of it, so a flow and a total
// never read it.
export function checkOwned(prog: Program, view: Item & { k: "view" }) {
  const record = prog.records.get(view.of);
  if (!record) return;
  for (const owned of view.owned) {
    const found = record.fields.find((field) => field.name === owned.name);
    if (!found) continue;
    if (found.personal) fail(owned.span, `${owned.name} is personal, and reaches only the window of ${found.personal} already`, `${owned.name}`);
    const to = record.fields.find((field) => field.name === owned.to);
    if (!to) fail(owned.span, `${owned.to} is not a field of ${record.name}`);
    if (to.type.name !== "Id") fail(owned.span, `${owned.name} reaches the window of the person ${owned.to} names, an Id, and ${owned.to} is ${showType(to.type)}`);
    if (owned.to === owned.name) fail(owned.span, `${owned.name} names the person it reaches, and is not hidden from the others`);
  }
}
