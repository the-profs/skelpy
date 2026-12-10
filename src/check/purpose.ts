// What a person's data is kept for, and how long (docs/design/personal.md). A field says it, `personal note of owner:
// Text keep 2.years for support`, and every declaration that uses the field, reading it, writing it, or showing or
// sending it, says one of its purposes: a use outside them does not compile. Each declaration answers for its own
// uses, so a pure that reads the field says it, and the effect that calls the pure does not.
//
// A person's data goes to another system, a model, a service over HTTP, or a database a query asks, only by a call
// that says what for, `helper.ask(prompt) for support`: a purpose of the effect, and of every field what is sent
// was made from, however many lets and pures it went through.
import { CompileError, CompileErrors, type Span } from "../errors/errors.ts";
import type { SExpr, SType } from "../syntax/expr.ts";
import { showType } from "../syntax/show.ts";
import type { Item } from "../syntax/parser.ts";
import type { Program } from "./program.ts";
import type { Ty } from "./types.ts";
import { isDatabase, waitsOn } from "./expr.ts";
import { carriesPersonal } from "./personal.ts";
import { eachStmt, walkExpr, walkStmts } from "./walk.ts";

type User = Item & ({ k: "effect" } | { k: "pure" } | { k: "view" } | { k: "message" });

// How a declaration that says a purpose starts: `effect open(...) for support`.
function header(user: User): string {
  if (user.k === "view" || user.k === "message") return `${user.k} ${user.name}(${user.of})`;
  return `${user.k} ${user.name}(...)${user.ret ? ` -> ${showType(user.ret)}` : ""}`;
}

export function checkPurposes(prog: Program) {
  const errors: CompileError[] = [];
  const err = (span: Span, reason: string, help?: string) => errors.push(new CompileError(reason, span, help));
  const used = new Set<string>();
  const known = (names: string[] | undefined, span: Span) => {
    for (const name of names ?? []) if (!prog.purposes.has(name)) err(span, `${name} is not a purpose`, `purpose ${name} "what it is for", which the record of processing says`);
  };
  for (const record of prog.records.values()) {
    for (const field of record.fields) {
      const span = field.span ?? record.span;
      known(field.purposes, span);
      for (const name of field.purposes ?? []) used.add(name);
      if (!field.personal && field.purposes) err(span, `${record.name}.${field.name} is no person's, and only a person's data is kept for a purpose`, `personal ${field.name} of <the field that names the person>`);
      if (!field.personal && field.keep !== undefined) err(span, `${record.name}.${field.name} is no person's, and only a person's data is cleared after a time`, "remove keep, or say whose it is");
    }
  }
  const users: User[] = [...prog.effects.values(), ...prog.pures.values(), ...prog.views.values(), ...prog.messages.values()];
  for (const user of users) known(user.purposes, user.span);
  // A use of a field kept for purposes, by a declaration that says none of them.
  const use = (user: User, record: string | undefined, field: string, span: Span) => {
    const purposes = record ? prog.records.get(record)?.fields.find((item) => item.name === field)?.purposes : undefined;
    if (!purposes || purposes.some((name) => user.purposes?.includes(name))) return;
    const kept = `${record}.${field}, which is kept for ${purposes.join(", ")}`;
    const said = user.purposes ? `, and is for ${user.purposes.join(", ")}` : ", and says no purpose";
    err(span, `${user.k} ${user.name} uses ${kept}${said}`, `${header(user)} for ${purposes[0]}, if that is what it is for`);
  };
  const exprs = (user: User, e: SExpr) => {
    if (e.k === "field") use(user, e.rec, e.name, e.at ?? e.span);
    if (e.k === "record") for (const given of e.fields) use(user, e.name, given.name, given.at ?? e.span);
  };
  for (const user of users) {
    if (user.k === "view" || user.k === "message") {
      for (const field of user.fields) use(user, user.of, field, user.span);
      continue;
    }
    if (user.k === "pure") {
      walkExpr(user.body, (e) => exprs(user, e));
      continue;
    }
    // `forget` is the person's right, not a use of what it clears.
    if (user.name === "forget") continue;
    walkStmts(user.body, (e) => exprs(user, e));
    eachStmt(user.body, (stmt) => {
      if (stmt.k !== "write") return;
      for (const step of stmt.path.steps) if (step.k === "field") use(user, step.rec, step.name, step.at ?? stmt.span);
    });
  }
  for (const effect of prog.effects.values()) checkSends(prog, effect, err, used);
  for (const purpose of prog.purposes.values()) if (!used.has(purpose.name)) err(purpose.span, `nothing is kept for ${purpose.name}`, "say it on the fields kept for it, personal note of owner: Text for ..., or remove it");
  if (errors.length === 1) throw errors[0]!;
  if (errors.length > 1) throw new CompileErrors(errors);
}

// The calls of an effect that send to another system: each that sends a person's data says a purpose, and one that
// sends none says none.
function checkSends(prog: Program, effect: Item & { k: "effect" }, err: (span: Span, reason: string, help?: string) => void, used: Set<string>) {
  const fields = madeFrom(prog, effect);
  walkStmts(effect.body, (e) => {
    if (e.k !== "method") return;
    const secret = waitsOn(prog, e);
    if (!secret) {
      if (e.purpose) err(e.purpose.span, `for says what a call to another system sends a person's data for, and ${showCall(e)} is not one`, "remove it");
      return;
    }
    // A query's text is the program's; what it sends are its values.
    const sent = isDatabase(secret.source) ? e.args.slice(1) : e.args;
    const personal = sent.filter((arg) => prog.types.get(arg)?.personal || carriesPersonal(prog, prog.types.get(arg)));
    const from = [...new Set(personal.flatMap((arg) => [...fields(arg), ...carried(prog, prog.types.get(arg))]))].sort();
    const kept = from.flatMap((field) => {
      const [record, name] = field.split(".");
      const purposes = prog.records.get(record!)?.fields.find((item) => item.name === name)?.purposes;
      return purposes ? [{ field, purposes }] : [];
    });
    const call = showCall(e);
    if (!e.purpose) {
      if (!personal.length) return;
      const offered = kept[0]?.purposes[0] ?? effect.purposes?.[0] ?? [...prog.purposes.keys()][0];
      err(e.span, `${call} sends a person's data to ${secret.name}, and says no purpose`, offered ? `${call} for ${offered}, if that is what it is for` : `purpose <name> "what it is for", and ${call} for <name>`);
      return;
    }
    const purpose = e.purpose.name;
    if (!personal.length) {
      err(e.purpose.span, `${call} sends nothing of a person's, and needs no purpose`, `remove for ${purpose}`);
      return;
    }
    if (!prog.purposes.has(purpose)) {
      err(e.purpose.span, `${purpose} is not a purpose`, `purpose ${purpose} "what it is for", which the record of processing says`);
      return;
    }
    used.add(purpose);
    prog.sends.push({ effect: effect.name, system: secret.name, purpose, fields: from });
    // forget clears every copy the program makes (design-limits rule 14), and could not reach one kept by another
    // system. A query only reads what it is sent.
    if (!isDatabase(secret.source) && !secret.keepsNothing && secret.forgetPath === undefined) {
      const help = secret.source === "http"
        ? `secret ${secret.name} = http(...) forget "/people/{id}", the path where ${secret.name} deletes a person, or keeps nothing, if it keeps nothing of what it is sent`
        : `secret ${secret.name} = model(...) keeps nothing, if ${secret.name} keeps nothing of what it is sent; otherwise send it nothing of a person's`;
      err(e.span, `${call} sends a person's data to ${secret.name}, which may keep it where forget does not reach`, help);
    }
    // The stand-in of tests runs a query that names no kind as it is, an insert too.
    if (secret.source === "connect" && !e.kind) {
      err(e.span, `${call} sends a person's data to ${secret.name}, which may keep it where forget does not reach`, `${secret.name}.${e.name}[Row]("select ..."): a query that names the kind of its rows only reads`);
    }
    if (!effect.purposes?.includes(purpose)) {
      const said = effect.purposes ? `, and is for ${effect.purposes.join(", ")}` : ", and says no purpose";
      err(e.purpose.span, `effect ${effect.name} sends to ${secret.name} for ${purpose}${said}`, `${header(effect)} for ${purpose}, if that is what it is for`);
    }
    for (const { field, purposes } of kept) {
      if (!purposes.includes(purpose)) err(e.purpose.span, `${call} sends ${field}, which is kept for ${purposes.join(", ")}, for ${purpose}`, `${call} for ${purposes[0]}, if that is what it is for, or keep ${field} for ${purpose} too`);
    }
  });
}

function showCall(e: SExpr & { k: "method" }): string {
  return `${e.recv.k === "name" ? e.recv.n : "..."}.${e.name}(...)`;
}

// The personal fields of records a value of an effect is made from, as `Record.field`: those it reads, those the
// lets and the items of loops it names were made from, and those the pures it calls read, through the pures they
// call. A name the effect does not make, a parameter, is made from no field.
function madeFrom(prog: Program, effect: Item & { k: "effect" }): (e: SExpr) => Set<string> {
  const made = new Map<string, SExpr[]>();
  eachStmt(effect.body, (stmt) => {
    if (stmt.k === "let") made.set(stmt.name, [...(made.get(stmt.name) ?? []), stmt.expr]);
    if (stmt.k === "for") made.set(stmt.item, [...(made.get(stmt.item) ?? []), stmt.list]);
  });
  const pures = new Map<string, Set<string>>();
  // The names a pure's body uses are its own, so it is read without the effect's.
  const of = (e: SExpr, seen: Set<string>, lets = made): Set<string> => {
    const out = new Set<string>();
    walkExpr(e, (part) => {
      if (part.k === "field" && part.rec && prog.records.get(part.rec)?.fields.some((item) => item.name === part.name && item.personal)) out.add(`${part.rec}.${part.name}`);
      if (part.k === "name" && lets.has(part.n) && !seen.has(part.n)) {
        seen.add(part.n);
        for (const expr of lets.get(part.n)!) for (const field of of(expr, seen, lets)) out.add(field);
      }
      if ((part.k === "call" || part.k === "preview") && prog.pures.has(part.name)) for (const field of pure(part.name)) out.add(field);
    });
    return out;
  };
  const pure = (name: string): Set<string> => {
    const known = pures.get(name);
    if (known) return known;
    const out = new Set<string>();
    pures.set(name, out);
    for (const field of of(prog.pures.get(name)!.body, new Set(), new Map())) out.add(field);
    return out;
  };
  return (e) => of(e, new Set());
}

// The personal fields a value of a kind holds whole: a row sent is all of its person's fields, and those of the
// records inside it.
function carried(prog: Program, ty: Ty | undefined): string[] {
  if (!ty) return [];
  if (ty.k === "list" || ty.k === "opt") return carried(prog, ty.of);
  return ty.k === "rec" ? held(prog, ty.name, new Set()) : [];
}

function held(prog: Program, record: string, seen: Set<string>): string[] {
  if (seen.has(record)) return [];
  seen.add(record);
  const inner = (type: SType): string[] => [...(prog.records.has(type.name) ? held(prog, type.name, seen) : []), ...(type.arg ? inner(type.arg) : [])];
  return (prog.records.get(record)?.fields ?? []).flatMap((item) => [...(item.personal ? [`${record}.${item.name}`] : []), ...inner(item.type)]);
}
