// `skelpy why`: why a value is what it is. `why Home o.note` says through which flow, view, and `allow` a value
// reaches a screen, which the compiler knows; `why orders[<id>].qty` says which events of the log made it, who
// called them, and when. A person's value is never printed: the answer says that it changed, and not to what.
import { showExpr } from "../syntax/show.ts";
import type { Program } from "../check/program.ts";
import type { Ui } from "../syntax/ui.ts";
import { eachUi, walkExpr } from "../check/walk.ts";
import type { Relation } from "../check/relation.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Event } from "../log/log.ts";
import { equal, field, idKey, show, type Value } from "../value/value.ts";
import { fieldOwner, tiedReaders } from "./map.ts";
import { openTo, screenSurface } from "./surface.ts";

// The name of the program a person writes, `stock`, as the program holds it: itself, or a module's, `shop.stock`.
function declared(names: Iterable<string>, written: string): string | undefined {
  const all = [...names];
  return all.find((name) => name === written) ?? all.find((name) => name.endsWith(`.${written}`));
}

// Through what a name a screen reads reaches its window: each step one line.
export function whyReaches(prog: Program, screenName: string, path: string): string[] {
  const screen = prog.screens.get(screenName);
  if (!screen) throw new Error(`no screen is named ${screenName}; the screens are ${[...prog.screens.keys()].join(", ")}`);
  const [head, ...fields] = path.split(".");
  const open = `screen ${screenName} is open ${openTo(screen.allow)}`;
  let row: (Ui & { k: "for" }) | undefined;
  eachUi(screen.ui, (node) => {
    if (node.k === "for" && node.item === head && !row) row = node;
  });
  if (row && !row.source) return rowReaches(prog, row, fields, open);
  if (row) return [`${head} is a row of presence: what the windows on the screen say of themselves, and nothing of the server's`, open];
  const surface = screenSurface(prog, screenName)!;
  const flow = declared(prog.flows.keys(), path);
  const shared = declared(prog.shared.keys(), head!);
  const read = surface.reads.find((one) => one.name === path || one.name === flow || (shared !== undefined && one.name === shared));
  if (!read) return [`${screenName} reads no ${path}, so no window of it receives it`];
  const what = shared && fields.length ? `${fields.join(".")} of ${shared}` : read.name;
  return [`${what}: ${read.says}`, open];
}

function rowReaches(prog: Program, row: Ui & { k: "for" }, fields: string[], open: string): string[] {
  const flow = prog.flows.get(row.flow)!;
  const view = prog.views.get(flow.view)!;
  const record = prog.records.get(view.of);
  const rows = flow.where ? `the rows of ${flow.collection} where ${showExpr(flow.where)}` : `every row of ${flow.collection}`;
  const out = [`${row.item} is a row of flow ${flow.name}: ${rows}, at most ${flow.limit}, kept current`];
  const to = openTo(view.allow);
  const name = fields[0];
  if (name === undefined) {
    out.push(`through view ${view.name}, open ${to}, which shows ${view.fields.join(", ")}`, open);
    return out;
  }
  const lookup = view.lookups.find((one) => one.name === name);
  if (lookup) {
    out.push(`${name} is a copy view ${view.name} reads from ${lookup.replica}[${lookup.key}].${lookup.field}, which may be old; the view is open ${to}`, open);
    return out;
  }
  if (!view.fields.includes(name)) return [...out, `view ${view.name} does not show ${name}, so no window receives it`];
  out.push(`view ${view.name} shows ${name}, and is open ${to}`);
  for (const relation of relationsOf(prog, view.allow)) {
    out.push(`${relation.name.slice(relation.name.lastIndexOf(".") + 1)} is a relation: a row of ${relation.collection} ties the person to the ${relation.record} its ${relation.by} names, and the window receives the row again when such a row comes or goes`);
  }
  const found = record?.fields.find((one) => one.name === name);
  const owner = found ? fieldOwner(view, found) : undefined;
  const tied = found ? tiedReaders(prog, view, found) : undefined;
  if (owner) out.push(`${name} is personal data of ${owner}: only the window of the person ${owner} names${tied ? `, and those of ${tied}, receive` : " receives"} it, and every other receives it sealed`);
  else if (tied) out.push(`only the windows of ${tied} receive ${name}, and every other receives it sealed`);
  out.push(open);
  return out;
}

// The relations a condition reads, each once.
function relationsOf(prog: Program, expr: SExpr | null): Relation[] {
  const found = new Map<string, Relation>();
  if (expr) walkExpr(expr, (e) => {
    const relation = e.k === "related" ? prog.relations.get(e.relation) : undefined;
    if (relation) found.set(relation.name, relation);
  });
  return [...found.values()];
}

// What the log says made a value: each event that changed it, who called it, when, and from what to what. A caller
// the program names, the clock, the operator, or a gate, is said by its name.
// A value of the program as a person writes it, `stock`, `orders[<id>]`, or `orders[<id>].qty`: the stored name, the
// row by the hex of its id, and the fields inside. `config.fee` is a field of a shared record when `config` is the
// shared name.
export function valuePath(prog: Program, path: string): { name: string; id?: string; fields: string[] } {
  const parsed = /^([A-Za-z_][\w.]*?)(?:\[([0-9a-f]{32})\])?((?:\.[A-Za-z_]\w*)*)$/.exec(path);
  if (!parsed) throw new Error(`${path} is not a value of the program: write stock, orders[<id>], or orders[<id>].qty`);
  let [, written, id, rest] = parsed as unknown as [string, string, string | undefined, string];
  let name = declared(prog.shared.keys(), written);
  while (!name && written.includes(".") && !id) {
    rest = `${written.slice(written.lastIndexOf("."))}${rest}`;
    written = written.slice(0, written.lastIndexOf("."));
    name = declared(prog.shared.keys(), written);
  }
  if (!name) throw new Error(`the program holds no ${written}; what it holds is ${[...prog.shared.keys()].join(", ")}`);
  return { name, ...(id ? { id } : {}), fields: rest.split(".").filter((one) => one !== "") };
}

export function whyHistory(prog: Program, events: Event[], path: string, named: Map<string, Value> = new Map()): string[] {
  const names = new Map([...named].map(([name, id]) => [idKey(id), `the ${name}`]));
  const { name, id, fields } = valuePath(prog, path);
  const personal = isPersonal(prog, name, fields);
  const old = new Set([name, ...[...prog.renames].filter(([, now]) => now === name).map(([was]) => was)]);
  const out: string[] = [];
  for (const event of events) {
    if (event.writes.t !== "rec") continue;
    for (const [key, written] of event.writes.f) {
      if (!old.has(key)) continue;
      // A collection asked for whole is changed by an event that wrote it whole, or by each row it wrote, said by its
      // row.
      const changes = id === undefined ? rowChanges(written) : [{ row: "", ...(rowChange(written, id) ?? { before: undefined, after: undefined }) }];
      for (const change of changes) {
        if (!change.before || !change.after) continue;
        const before = fieldsAt(change.before, fields);
        const after = fieldsAt(change.after, fields);
        if (equal(before, after)) continue;
        const values = personal || hasPersonal(before) || hasPersonal(after) ? "changed it, a person's value, which is not printed" : `${shown(before)} -> ${shown(after)}`;
        out.push(`#${event.seq} ${new Date(Number(event.time)).toISOString()} ${event.name}, called by ${names.get(idKey(event.caller)) ?? idKey(event.caller)}: ${change.row ? `${name}[${change.row}] ` : ""}${values}`);
      }
    }
  }
  return out.length ? out : [`no event of the log changed ${path}`];
}

function changeOf(written: Value): { before: Value; after: Value } | null {
  const before = field(written, "before");
  const after = field(written, "after");
  return before && after ? { before, after } : null;
}

// What an event wrote of a value asked for whole: the value written whole, or each row of a collection it wrote, by
// the hex of its id.
function rowChanges(written: Value): { row: string; before?: Value; after?: Value }[] {
  const rows = field(written, "rows");
  if (rows?.t !== "list") return [{ row: "", ...(changeOf(written) ?? {}) }];
  return rows.xs.map((patch) => ({ row: idKey(field(patch, "id")!), before: field(patch, "before"), after: field(patch, "after") }));
}

// The change to one row of a collection, by the hex of its id, in what an event wrote.
function rowChange(written: Value, id: string): { before: Value; after: Value } | null {
  const rows = field(written, "rows");
  if (rows?.t !== "list") return changeOf(written);
  for (const patch of rows.xs) {
    const key = field(patch, "id");
    if (key && idKey(key) === id) return { before: field(patch, "before")!, after: field(patch, "after")! };
  }
  return null;
}

export function fieldsAt(value: Value, fields: string[]): Value {
  let out = value;
  for (const name of fields) {
    const inner = out.t === "some" ? out.v : out;
    out = field(inner, name) ?? { t: "none" };
  }
  return out;
}

function hasPersonal(value: Value): boolean {
  // A log read without the keys of its people, as `skelpy why` reads it, gives each sealed value as forgotten: it is
  // still a person's value, and why says nothing of it either way.
  if (value.t === "personal" || value.t === "locked" || value.t === "sealed" || value.t === "forgotten") return true;
  if (value.t === "rec") return value.f.some(([, inner]) => hasPersonal(inner));
  if (value.t === "list") return value.xs.some(hasPersonal);
  if (value.t === "some") return hasPersonal(value.v);
  return false;
}

// Whether the value a path names is a person's by its declaration: a personal field of the record the shared value
// holds, or of each row of it.
function isPersonal(prog: Program, name: string, fields: string[]): boolean {
  const type = prog.shared.get(name)?.type;
  const record = prog.records.get(type?.arg?.name ?? type?.name ?? "");
  return fields.length > 0 && (record?.fields.some((one) => one.name === fields[0] && one.personal) ?? false);
}

function shown(value: Value): string {
  return value.t === "none" ? "nothing" : show(value);
}
