// What the server keeps apart, in a program with a tenant (docs/design/tenants.md, check/tenant.ts). A call runs in
// one place: inside an organisation, where a collection of its rows is read as those rows only, and what it writes is
// put back among the rows of the others, which it never touches; outside any, where it sees no organisation's rows
// and may make an organisation; or across them, where it reads and writes them all.
import type { Program } from "../check/program.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Span } from "../errors/errors.ts";
import type { Tenant } from "../check/tenant.ts";
import { carryRows, fingerprint, rowAt, rowsWith } from "../value/rows.ts";
import { equal, field, idKey, listOf, type Value } from "../value/value.ts";

export type Place = { k: "inside"; id: Value } | { k: "outside" } | { k: "across" };

// Whether a row of a collection belongs to the organisation: its field says so, or, of the organisations, it is it.
function belongs(tenant: Tenant, name: string, row: Value, id: Value): boolean {
  if (tenant.organisations.has(name)) return equal(field(row, "id") ?? { t: "none" }, id);
  return equal(field(row, tenant.field) ?? { t: "none" }, id);
}

// Whether a collection is one a place reads only part of: an organisation's rows, or the organisations.
export function kept(tenant: Tenant, name: string): boolean {
  return tenant.organisations.has(name) || tenant.scoped.has(name);
}

// The field a row of a collection belongs by: its own Id, of the organisations.
function byField(tenant: Tenant, name: string): string {
  return tenant.organisations.has(name) ? "id" : tenant.field;
}

// A collection as a call in this place reads it. Inside an organisation, its rows, found by the index of the field
// they belong by, which the server carries from one write to the next, so a call costs the rows of its organisation
// and not every organisation's.
export function viewOf(tenant: Tenant, name: string, value: Value, place: Place): Value {
  if (!kept(tenant, name) || place.k === "across" || value.t !== "list") return value;
  if (place.k === "outside") return { t: "list", xs: [] };
  const print = fingerprint(place.id);
  if (print === null) return { t: "list", xs: value.xs.filter((row) => belongs(tenant, name, row, place.id)) };
  // A list is not changed, so its rows of an organisation are found once: a call reads its collections again
  // after each write, and puts back what it wrote against them.
  let byOrganisation = views.get(value.xs);
  if (!byOrganisation) views.set(value.xs, (byOrganisation = new Map()));
  const found = byOrganisation.get(print);
  if (found) return found;
  const view: Value = { t: "list", xs: rowsWith(value.xs, byField(tenant, name), print).filter((row) => belongs(tenant, name, row, place.id)) };
  byOrganisation.set(print, view);
  return view;
}

const views = new WeakMap<readonly Value[], Map<string, Value>>();

// What a call in this place wrote of a collection, put back among the rows it did not see: each row it changed or
// made where it is, or at the end, and each it dropped gone, with the places of the rows carried, as a write of
// the program carries them. `before` is the collection as the call read it, and `fresh` the organisations a call
// outside any makes, whose first rows it writes with them. A reason when it wrote a row that is not its own to
// write, which the call is refused for.
export function mergeInto(tenant: Tenant, name: string, whole: Value, before: Value, after: Value, place: Place, fresh: Value[]): Value | string {
  if (!kept(tenant, name) || place.k === "across") return after;
  const read = listOf(before);
  const wrote = listOf(after);
  const kept0 = new Set(read);
  const kept1 = new Set(wrote);
  let xs: readonly Value[] = listOf(whole);
  const at = (row: Value) => {
    const id = field(row, "id");
    return id ? rowAt(xs, id, true) : -1;
  };
  for (const row of read) {
    if (kept1.has(row)) continue;
    const place = at(row);
    if (place < 0) continue;
    const next = [...xs.slice(0, place), ...xs.slice(place + 1)];
    carryRows(xs, next, place, place);
    xs = next;
  }
  for (const row of wrote) {
    if (kept0.has(row)) continue;
    // A row made inside an organisation is its own, which the compiler filled; outside any, only an organisation.
    if (place.k === "inside" && !belongs(tenant, name, row, place.id)) return `a row of ${name} that is not this organisation's`;
    if (place.k === "outside" && !tenant.organisations.has(name) && !fresh.some((id) => belongs(tenant, name, row, id))) return `a row of ${name} of an organisation the call did not make`;
    const found = at(row);
    if (found >= 0 && (place.k === "outside" || !belongs(tenant, name, xs[found]!, place.id))) return `${name} has a row of that Id in another organisation`;
    const next = xs.slice();
    if (found >= 0) next[found] = row;
    else next.push(row);
    carryRows(xs, next, found >= 0 ? found : xs.length, found >= 0 ? found + 1 : next.length);
    xs = next;
  }
  return { t: "list", xs: xs as Value[] };
}

// The organisations a call outside any made: those it wrote that were not there before it. It reads none, so every
// organisation it wrote is one it made, or one it put back as it was.
export function made(tenant: Tenant, writes: [string, Value][], before: Value | undefined): Value[] {
  const there = new Set(listOf(before).flatMap((row) => (field(row, "id") ? [idKey(field(row, "id")!)] : [])));
  return writes.filter(([name]) => name === tenant.collection).flatMap(([, value]) => listOf(value).flatMap((row) => {
    const id = field(row, "id");
    return id && !there.has(idKey(id)) ? [id] : [];
  }));
}

// Which rows of a collection a window's flow reads, besides its own `where`: those of the window's organisation,
// `tenant`. On a screen outside any, `outside`, none, but the rows of the members that name the caller, so a person
// sees the organisations they belong to and picks one, and those of a relation across organisations that name them. Null for a collection of the whole program. Each is a field
// equal to a value of the window, which a flow finds its rows by without reading the others.
export function keptTo(prog: Program, collection: string, span: Span, outside: boolean): SExpr | null {
  const tenant = prog.tenant;
  if (!tenant || !kept(tenant, collection)) return null;
  const name = (n: string): SExpr => ({ k: "name", n, span });
  const is = (a: string, b: string): SExpr => ({ k: "binop", op: "==", a: name(a), b: name(b), span });
  if (!outside) return is(tenant.organisations.has(collection) ? "id" : tenant.field, "tenant");
  // A relation across organisations is read so too: a guest finds there what is shared with them, in any.
  const guests = [...prog.relations.values()].some((relation) => relation.across && relation.collection === collection);
  return collection === tenant.membersCollection || guests ? is("person", "caller") : { k: "bool", v: false, span };
}

// The organisation a row of a collection is of: its own Id, for one of the organisations.
function organisationOf(tenant: Tenant, name: string, row: Value): Value | undefined {
  return tenant.organisations.has(name) ? field(row, "id") : field(row, tenant.field);
}

// Whether a row read from a copy, for a row of a flow, is of the same organisation, or of the whole program.
export function sameOrganisation(tenant: Tenant, source: string, row: Value, replica: string, found: Value): boolean {
  if (!kept(tenant, replica)) return true;
  const theirs = organisationOf(tenant, replica, found);
  const ours = kept(tenant, source) ? organisationOf(tenant, source, row) : undefined;
  return !!theirs && !!ours && equal(theirs, ours);
}

// The organisations a write took away: those of the list before that the list after does not hold.
export function closedBy(before: Value | undefined, after: Value | undefined): Value[] {
  const there = new Set(listOf(after).flatMap((row) => (field(row, "id") ? [idKey(field(row, "id")!)] : [])));
  return listOf(before).flatMap((row) => {
    const id = field(row, "id");
    return id && !there.has(idKey(id)) ? [id] : [];
  });
}

// The organisations whose rows stay when they are not there, as after a log was read: each value of the field rows
// belong by that no organisation is.
export function orphaned(tenant: Tenant, shared: Map<string, Value>): Value[] {
  const there = new Set(listOf(shared.get(tenant.collection)).flatMap((row) => (field(row, "id") ? [idKey(field(row, "id")!)] : [])));
  const found = new Map<string, Value>();
  for (const name of [...tenant.organisations, ...tenant.scoped.keys()]) {
    if (name === tenant.collection) continue;
    for (const row of listOf(shared.get(name))) {
      // A row that names no organisation, as one written before the program had a tenant and not given one by a
      // migration, is of none that was taken away.
      const id = organisationOf(tenant, name, row);
      if (id?.t === "id" && !there.has(idKey(id))) found.set(idKey(id), id);
    }
  }
  return [...found.values()];
}

// At most `room` rows of an organisation that is not there, taken out of the collections that hold them: the
// collections as they are after, for those that change. One event of the clock clears so many, so a commit stays
// bounded however many rows the organisation had (rule 18).
export function clearClosed(tenant: Tenant, shared: Map<string, Value>, id: Value, room: number): Map<string, Value> {
  const after = new Map<string, Value>();
  for (const name of [...tenant.organisations, ...tenant.scoped.keys()]) {
    if (name === tenant.collection || room <= 0) continue;
    const value = shared.get(name);
    if (value?.t !== "list") continue;
    const gone = new Set(listOf(viewOf(tenant, name, value, { k: "inside", id })).slice(0, room));
    if (!gone.size) continue;
    room -= gone.size;
    after.set(name, { t: "list", xs: value.xs.filter((row) => !gone.has(row)) });
  }
  return after;
}

// Whether a person belongs to an organisation: a row of the members in it names them, found by the index of `person`,
// so the test reads that person's memberships and not every organisation's.
export function isMember(prog: Program, shared: Map<string, Value>, id: Value, person: Value): boolean {
  const tenant = prog.tenant!;
  const rows = listOf(shared.get(tenant.membersCollection));
  const print = fingerprint(person);
  return (print === null ? rows : rowsWith(rows, "person", print)).some((row) => equal(field(row, tenant.field) ?? { t: "none" }, id) && equal(field(row, "person") ?? { t: "none" }, person));
}
