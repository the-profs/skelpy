// What a person's data is kept for, and how long (docs/design/personal.md). A field says it, `personal note of owner:
// Text keep 2.years for support`, and every declaration that uses the field, reading it, writing it, or showing or
// sending it, says one of its purposes: a use outside them does not compile. Each declaration answers for its own
// uses, so a pure that reads the field says it, and the effect that calls the pure does not.
import { CompileError, CompileErrors, type Span } from "../errors/errors.ts";
import type { SExpr } from "../syntax/expr.ts";
import { showType } from "../syntax/show.ts";
import type { Item } from "../syntax/parser.ts";
import type { Program } from "./program.ts";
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
      else if (field.keep !== undefined) err(span, `${record.name}.${field.name} says keep, and clearing a person's value on time is not built yet`, "remove keep: until it is, a value is kept until forget, as roadmap 4.4 says");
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
  for (const purpose of prog.purposes.values()) if (!used.has(purpose.name)) err(purpose.span, `nothing is kept for ${purpose.name}`, "say it on the fields kept for it, personal note of owner: Text for ..., or remove it");
  if (errors.length === 1) throw errors[0]!;
  if (errors.length > 1) throw new CompileErrors(errors);
}
