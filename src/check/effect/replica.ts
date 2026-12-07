import { fail } from "../../errors/errors.ts";
import type { SExpr } from "../../syntax/expr.ts";
import type { Item, Read } from "../../syntax/parser.ts";
import { showExpr } from "../../syntax/show.ts";
import type { Program } from "../program.ts";
import { pureReads } from "../pure.ts";
import { eachStmt, walkStmts } from "../walk.ts";

// A replica is a copy of a shared value that may be old: `replica listed of price`. That it is never mixed with the
// value it copies is a rule of its kind, `Replica[T]`, which the type checker keeps (types.ts). What is here is
// what an effect says it reads of one, and what a view reads of one.

// `reads catalog[product]`: an effect says what it reads of a replica, which may be old, and which row, so the map
// and the log say it, and a reader of the effect knows that what it read was a copy. A replica the effect writes
// itself is current to it, and is not said. What a pure it calls reads of one is read whole.
export function checkReads(prog: Program, effect: Item & { k: "effect" }) {
  const replica = (name: string) => !!prog.shared.get(name)?.replicaOf;
  for (const read of effect.reads) {
    const shared = prog.shared.get(read.name);
    if (!shared) fail(read.span, `unknown shared ${read.name}`);
    if (!shared.replicaOf) fail(read.span, `${read.name} is not a replica: an effect reads it as it is now`, `read a copy that may be old, replica copy of ${read.name}, or read ${read.name} itself without reads`);
    const key = read.key;
    if (key && !(key.k === "name" && (key.n === "caller" || effect.params.some((param) => param.name === key.n)))) {
      fail(key.span, `reads ${read.name}[...] names its row by caller or a parameter, known before the effect runs`);
    }
  }
  const written = new Set<string>();
  eachStmt(effect.body, (stmt) => {
    if (stmt.k === "write" || stmt.k === "drop") written.add(stmt.path.root);
  });
  // What the body reads of each replica: a row, by the text of its key, or all of it.
  const rows: { name: string; key: string; at: SExpr }[] = [];
  const whole: { name: string; at: SExpr }[] = [];
  const keyed = new Set<SExpr>();
  walkStmts(effect.body, (e) => {
    if (e.k === "index" && e.a.k === "name" && replica(e.a.n) && !written.has(e.a.n)) {
      rows.push({ name: e.a.n, key: showExpr(e.i), at: e });
      keyed.add(e.a);
    } else if (e.k === "name" && replica(e.n) && !written.has(e.n) && !keyed.has(e)) whole.push({ name: e.n, at: e });
    if ((e.k === "call" || e.k === "preview") && prog.pures.has(e.name)) {
      for (const name of pureReads(prog, e.name)) if (replica(name) && !written.has(name)) whole.push({ name, at: e });
    }
  });
  const used = new Set<Read>();
  const said = (name: string, key: string | null): Read | undefined =>
    effect.reads.find((read) => read.name === name && !read.key) ?? (key === null ? undefined : effect.reads.find((read) => read.name === name && read.key && showExpr(read.key) === key));
  for (const row of rows) {
    const read = said(row.name, row.key);
    if (!read) fail(row.at.span, `effect ${effect.name} reads ${row.name}[${row.key}], a copy that may be old, and does not say it`, `effect ${effect.name}(...) reads ${row.name}[${row.key}]`);
    used.add(read);
  }
  for (const item of whole) {
    const read = said(item.name, null);
    if (!read) fail(item.at.span, `effect ${effect.name} reads ${item.name}, a copy that may be old, and does not say it`, `effect ${effect.name}(...) reads ${item.name}`);
    used.add(read);
  }
  for (const read of effect.reads) {
    if (!used.has(read)) fail(read.span, `effect ${effect.name} says it reads ${read.name}${read.key ? `[${showExpr(read.key)}]` : ""}, and does not read it`, "take the reads away");
  }
}

// The record of a replica's rows, as the replica or what it copies says it: `shared products: List[Product]`.
export function replicaRecord(prog: Program, name: string): string | undefined {
  const replica = prog.shared.get(name);
  const said = replica?.type ?? (replica?.replicaOf ? prog.shared.get(replica.replicaOf)?.type : undefined);
  return said?.name === "List" && said.arg && prog.records.has(said.arg.name) ? said.arg.name : undefined;
}

// `title = catalog[course].title` in a view: a window is sent the field of a row of a replica, a copy that may be
// old, beside the row it sees. The row is found by a field the view shows, so the window learns nothing of what
// it hides, and what is sent is what every window may see of the replica's row: a field that a view of its record
// shows to anyone. Which rows a window gets, and their order, never depend on an old copy, so a flow neither
// filters nor sorts by such a field.
export function checkLookups(prog: Program, view: Item & { k: "view" }) {
  const record = prog.records.get(view.of);
  if (!record) return;
  for (const lookup of view.lookups) {
    const shared = prog.shared.get(lookup.replica);
    if (!shared) fail(lookup.span, `unknown shared ${lookup.replica}`);
    if (!shared.replicaOf) fail(lookup.span, `${lookup.replica} is not a replica: a view reads a row of a copy that may be old`, `replica copy of ${lookup.replica}, written by the effects that keep it`);
    if (record.fields.some((field) => field.name === lookup.name)) fail(lookup.span, `${lookup.name} is a field of ${record.name}, and a field read from a replica takes another name`);
    const key = record.fields.find((field) => field.name === lookup.key);
    if (!key) fail(lookup.span, `${lookup.key} is not a field of ${record.name}`);
    if (!view.fields.includes(lookup.key)) fail(lookup.span, `${lookup.key} is not in view ${view.name}, and a row of ${lookup.replica} is found by a field the view shows`, `show ${lookup.key} in ${view.name}`);
    if (key.personal) fail(lookup.span, `${lookup.key} is personal, and the row read by it would tell every window something of it`);
    if (key.type.name !== "Id") fail(lookup.span, `${lookup.replica} is read by the id of a row, an Id, and ${lookup.key} is ${key.type.name}`);
    const rows = replicaRecord(prog, lookup.replica);
    if (!rows) fail(lookup.span, `${lookup.replica} does not say what its rows are`, `shared ${shared.replicaOf}: List[Row] = []`);
    const found = prog.records.get(rows)!.fields.find((field) => field.name === lookup.field);
    if (!found) fail(lookup.span, `${lookup.field} is not a field of ${rows}`);
    const open = [...prog.views.values()].some((other) => other.of === rows && other.fields.includes(lookup.field) && other.allow?.k === "name" && other.allow.n === "anyone");
    if (found.personal || !open) fail(lookup.span, `${lookup.field} of ${rows} is not shown to anyone, and ${view.name} would show it to whoever sees a row`, `show ${lookup.field} in a view of ${rows} that allows anyone`);
  }
}
