// Relations: who a row of one collection ties to a row of another (docs/design/relations.md).
//
// `relation members of Project in memberships by project` says that a row of `memberships` ties its `person` to the
// Project its `project` names, with its `role` when it has one. `who in row.members as Owner` reads them: this file
// checks the declarations and writes, on each such expression, the collection it reads and the field that names the
// row, so that what reads a collection, the effects' reads, a window's flows, and the evaluator, sees it as any read of
// a collection. The kinds are checked with the others (check/types.ts).

import { CompileError, CompileErrors, type Span } from "../errors/errors.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Item } from "../syntax/parser.ts";

import type { Program } from "./program.ts";
import { eachStmt, walkExpr, walkItem } from "./walk.ts";

export type Relation = {
  name: string;
  // The record whose rows the relation ties people to, the collection of its rows, the field of those rows that names
  // one, and the field of their role, when they have one.
  record: string;
  collection: string;
  by: string;
  role?: string;
  // `across tenants`: it ties a person of any organisation, or of none, to a row of this one, a guest.
  across?: true;
  span: Span;
};

function last(name: string): string {
  return name.slice(name.lastIndexOf(".") + 1);
}

export function settleRelations(prog: Program, items: Item[]) {
  const errors: CompileError[] = [];
  const err = (span: Span, reason: string, help?: string) => errors.push(new CompileError(reason, span, help));
  for (const item of items) {
    if (item.k !== "relation") continue;
    const record = prog.records.get(item.record);
    if (!record) {
      err(item.span, `${item.record} is not a record, and a relation ties people to the rows of one`, `relation ${last(item.name)} of Project in memberships by project`);
      continue;
    }
    const shared = prog.shared.get(item.collection);
    const kept = shared?.type?.name === "List" ? shared.type.arg?.name : undefined;
    const rows = kept ? prog.records.get(kept) : undefined;
    if (!shared || !rows || shared.replicaOf) {
      err(item.span, `${item.collection} is not a collection of records, and a relation's rows are kept in one`, `shared ${item.collection}: List[Membership] = []`);
      continue;
    }
    const fieldOf = (name: string) => rows.fields.find((field) => field.name === name);
    if (fieldOf("person")?.type.name !== "Id") err(item.span, `${rows.name} says who a row ties by person: Id, which it does not have`, `add person: Id to record ${rows.name}`);
    if (fieldOf(item.by)?.type.name !== "Id") err(item.span, `${rows.name} names the ${last(item.record)} a row ties to by ${item.by}: Id, which it does not have`, `add ${item.by}: Id to record ${rows.name}`);
    const role = fieldOf("role");
    if (role && !prog.enums.has(role.type.name)) err(role.span ?? item.span, `role is what a row of ${item.collection} lets its person do, and it is one of an enum, not ${role.type.name}`, "enum Role { Owner Editor Reader }");
    for (const field of [fieldOf("person"), fieldOf(item.by), role]) {
      if (field?.personal) err(field.span ?? item.span, `${field.name} is personal, and who may read a row is not a person's to forget`, `keep ${field.name} a field that is not personal`);
    }
    if (item.across && !prog.tenant) err(item.span, "across tenants is for a program that keeps organisations apart", "remove across tenants");
    else if (item.across && !prog.tenant!.scoped.has(item.collection)) err(item.span, `${item.collection} is not kept by an organisation, and a relation across organisations ties a guest to a row of one`, `keep ${item.collection} a collection of an organisation's rows`);
    if (prog.relations.has(item.name)) continue;
    prog.relations.set(item.name, { name: item.name, record: item.record, collection: item.collection, by: item.by, ...(role ? { role: "role" } : {}), ...(item.across ? { across: true as const } : {}), span: item.span });
  }

  // `p.members` names a relation of its file, or of another by its last part when one relation has it.
  const find = (name: string, span: Span): Relation | undefined => {
    const own = prog.relations.get(name);
    if (own) return own;
    const named = [...prog.relations.values()].filter((relation) => last(relation.name) === last(name));
    if (named.length === 1) return named[0];
    if (named.length > 1) err(span, `${last(name)} is a relation of ${named.map((relation) => relation.record).join(" and of ")}`, "declare the relation in this file, or give each a name of its own");
    else err(span, `${last(name)} is not a relation`, `relation ${last(name)} of Project in memberships by project`);
    return undefined;
  };
  // `name to course.teachers` in a view names one too.
  for (const view of prog.views.values()) {
    for (const owned of view.owned) {
      if (!owned.relation) continue;
      const relation = find(owned.relation, owned.span);
      if (relation) owned.relation = relation.name;
    }
  }
  for (const item of items) {
    walkItem(item, (e) => {
      if (e.k !== "related") return;
      const relation = find(e.relation, e.span);
      if (!relation) return;
      e.relation = relation.name;
      e.rows = { k: "name", n: relation.collection, span: e.span };
      e.by = relation.by;
    });
  }
  if (errors.length) throw errors.length === 1 ? errors[0]! : new CompileErrors(errors);
}

// An effect that makes a row writes it with its first ties, each new, each naming it by the relation's field: the
// project and the membership of the person who opens it. They are all the new row's, which nothing else reaches
// before the call commits, and a row's ties are kept with it; so they are one transaction, as a row is (rule 1 of
// docs/design-limits.md).
export function makesWithTies(prog: Program, effect: Item & { k: "effect" }, identities: Set<string>): boolean {
  const rows = [...identities].map((key) => ({ collection: key.slice(0, key.indexOf("\0")), who: key.slice(key.indexOf("\0") + 1) }));
  if (!rows.every((row) => row.who.startsWith("fresh:") && row.who.indexOf(":") === row.who.lastIndexOf(":"))) return false;
  const keeps = (collection: string) => (prog.shared.get(collection)?.replicaOf ? undefined : prog.shared.get(collection)?.type?.arg?.name);
  const made = rows.filter((row) => [...prog.relations.values()].some((relation) => relation.record === keeps(row.collection)));
  if (made.length !== 1) return false;
  const row = made[0]!;
  const ties = [...prog.relations.values()].filter((relation) => relation.record === keeps(row.collection));
  const tieOf = (collection: string) => ties.find((relation) => relation.collection === collection);
  if (!rows.every((one) => one === row || tieOf(one.collection))) return false;
  // Each tie written names the row made, by a record whose field is the made row's name.
  let named = true;
  eachStmt(effect.body, (stmt) => {
    if (stmt.k !== "write") return;
    const relation = tieOf(stmt.path.root);
    if (!relation) return;
    const given = stmt.path.steps.length === 1 && stmt.expr.k === "record" ? stmt.expr.fields.find((one) => one.name === relation.by)?.value : undefined;
    if (!(given?.k === "name" && `fresh:${given.n}` === row.who)) named = false;
  });
  return named;
}

// Whether a condition reads a relation across organisations: a screen, a view, or an effect whose `allow` does is
// what lets a guest in, a person who is not a member of the organisation (docs/design/relations.md). Each still
// holds only when its `allow` does.
export function readsGuests(prog: Program, expr: SExpr | null | undefined): boolean {
  let found = false;
  if (expr) walkExpr(expr, (e) => {
    if (e.k === "related" && prog.relations.get(e.relation)?.across) found = true;
  });
  return found;
}

// The `allow` of an effect, which its body starts with.
export function allowOf(effect: Item & { k: "effect" }): SExpr | null {
  const first = effect.body[0];
  return first?.k === "allow" ? first.expr : null;
}
