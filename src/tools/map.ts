// `skelpy map`: the rules of a program in its own words, computed from the program. Who may call each effect, what
// it changes, what it schedules, what it reads from a database and writes to one; which effects change each piece
// of state and which screens show it; whose personal data each field is. A person who reads the logic of a program
// and not its code reads this, and `diffMaps` says what a change to the program changed in it.
import { keptText, membersText, placeText, tenantGuarantees } from "./organisations.ts";
import { showDuration, showType, showExpr } from "../syntax/show.ts";
import type { Program } from "../check/program.ts";
import type { Action, Ui } from "../syntax/ui.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Field, Item, Stmt } from "../syntax/parser.ts";
import { eachUi, innerBlocks, uiActions, walkExpr, walkStmts } from "../check/walk.ts";
import { replicaRecord } from "../check/effect/replica.ts";
import { showOwned } from "../check/personal.ts";
import { isDatabase, waitsOn } from "../check/expr.ts";

export type EffectMap = {
  name: string;
  params: string[];
  result?: string;
  // The condition of `allow`, as the program writes it.
  allow: string;
  changes: string[];
  calls: string[];
  schedules: string[];
  // What it reads of a replica, a copy that may be old: `catalog[product]`, or `catalog` whole.
  copies: string[];
  reads: string[];
  writes: string[];
  // The models and services it asks, each with what of a person's it sends them and what for.
  sends: string[];
  forgets: boolean;
  declassifies: boolean;
  // Who runs it besides a window: a screen's button or input, the clock, a gate, another effect.
  from: string[];
  // In a program with a tenant, where it runs: inside the organisation of the call, outside any, or across them.
  place?: string;
};

export type StateMap = { name: string; type: string; changedBy: string[]; shownOn: string[] };
// A flow: the rows of a collection a screen shows, through a view, to whom its condition lets see them.
export type FlowMap = { name: string; of: string; view: string; where: string };
// A view: the fields of a record that a window receives through it, and to whom.
export type ViewMap = { name: string; of: string; fields: string[]; allow: string };
export type RecordMap = { name: string; personal: string[] };
// A field of a record, `Booking.note`: whose personal data it is, and every way it leaves the server, each said as
// who sees it and through what.
export type FieldMap = { name: string; personal?: string; seen: string[] };
// `runs` is the code that is not Skelpy's that a screen runs: each widget, by its file (roadmap 3.10).
export type ScreenMap = { name: string; allow: string; shows: string[]; calls: string[]; runs?: string[] };
export type ProgramMap = {
  effects: EffectMap[];
  state: StateMap[];
  records: RecordMap[];
  fields: FieldMap[];
  screens: ScreenMap[];
  flows: FlowMap[];
  views: ViewMap[];
  clock: string[];
  gates: string[];
  connections: string[];
  // The rules of the state, as they are written: what the tests and a simulation check after each step.
  invariants: string[];
  // What the compiler enforces, each a sentence a reviewer reads and `--diff` compares: where each value can go.
  guarantees: string[];
};


function initText(item: Item & { k: "shared" }): string {
  if (item.type) return showType(item.type);
  if (item.init.k === "list") return "a list";
  if (item.init.k === "int") return "Int";
  if (item.init.k === "text" || item.init.k === "interp") return "Text";
  if (item.init.k === "bool") return "Bool";
  if (item.init.k === "money") return `Money[${item.init.cur.toLowerCase()}]`;
  return showExpr(item.init);
}

// The calls a screen's buttons and inputs make, and the shared names it shows.
function screenCalls(ui: Ui[]): string[] {
  const out: string[] = [];
  const action = (a: Action) => {
    if (a.k === "call") out.push(a.name);
  };
  eachUi(ui, (node) => {
    for (const one of uiActions(node)) action(one);
  });
  return [...new Set(out)];
}

// Another system as the record of processing and the map name it: a model or a service by its address, a database
// by what it is and where its address is read.
export function systemText(prog: Program, name: string): string {
  const secret = prog.secrets.find((item) => item.name === name);
  if (!secret) return name;
  const keeps = secret.keepsNothing ? ", which keeps nothing of it, as the program says" : secret.forgetPath !== undefined ? `, which deletes a person's data when forget asks it, at ${secret.forgetPath}` : "";
  if (secret.source === "model") return `${name}, a model at ${secret.address}${keeps}`;
  if (secret.source === "http") return `${name}, a service at ${secret.address}${keeps}`;
  const where = secret.source === "connect" ? secret.env : secret.file ?? `the address in ${secret.env}`;
  return `${name}, a database of ${secret.source === "connect" ? "memory" : secret.source} at ${where}`;
}

function effectMap(prog: Program, effect: Item & { k: "effect" }): EffectMap {
  const allow = effect.body.find((stmt) => stmt.k === "allow");
  const changes = new Set<string>();
  const calls = new Set<string>();
  const schedules: string[] = [];
  const reads: string[] = [];
  const writes: string[] = [];
  const sends: string[] = [];
  let forgets = false;
  // A message sent in a `for` is said with the list it is sent for, and how many at most.
  const visit = (stmts: Stmt[], each = "") => {
    for (const stmt of stmts) {
      if (stmt.k === "write" || stmt.k === "drop") {
        const row = stmt.path.steps.some((step) => step.k === "index");
        changes.add(row ? `${stmt.path.root} (a row)` : stmt.path.root);
      }
      if (stmt.k === "call") calls.add(stmt.name);
      if (stmt.k === "forget") forgets = true;
      if (stmt.k === "after") {
        const outcome = `${stmt.then ? ` then ${stmt.then.name}` : ""}${stmt.compensate ? ` else ${stmt.compensate.name}` : ""}`;
        const key = stmt.key ? ` once by ${showExpr(stmt.key)}` : "";
        if (stmt.exec) {
          const sql = stmt.args[0];
          writes.push(`${stmt.exec.conn}: ${sql?.k === "text" ? sql.s.trim().replace(/\s+/g, " ") : "?"}${key}${outcome}${each}`);
        } else schedules.push(`${stmt.name}(${stmt.args.map(showExpr).join(", ")}) after ${stmt.ms} ms${key}${outcome}${each}`);
      }
      if (stmt.k === "stop") schedules.push(`stops ${stmt.name}(${stmt.args.map(showExpr).join(", ")})${each}`);
      const inner = stmt.k === "for" ? `, for each ${stmt.item} in ${showExpr(stmt.list)}, at most ${stmt.limit}` : each;
      for (const block of innerBlocks(stmt)) visit(block, inner);
    }
  };
  visit(effect.body);
  let declassifies = false;
  walkStmts(effect.body, (e: SExpr) => {
    if (e.k === "declassify") declassifies = true;
    if (e.k === "method" && (e.name === "query" || e.name === "one") && e.recv.k === "name") {
      const sql = e.args[0];
      reads.push(`${e.recv.n}: ${sql?.k === "text" ? sql.s.trim().replace(/\s+/g, " ") : "?"}${e.purpose ? `, a person's data for ${e.purpose.name}` : ""}`);
    }
    const on = e.k === "method" ? waitsOn(prog, e) : undefined;
    if (e.k === "method" && on && !isDatabase(on.source)) sends.push(`${systemText(prog, on.name)}: ${e.name}${e.purpose ? `, a person's data for ${e.purpose.name}` : ", nothing of a person's"}`);
  });
  return {
    name: effect.name,
    params: effect.params.filter((param) => !param.secret).map((param) => `${param.personal ? `personal ${param.name} of ${param.personal}` : param.name}: ${showType(param.type)}`),
    ...(effect.ret ? { result: showType(effect.ret) } : {}),
    allow: allow && allow.k === "allow" ? showExpr(allow.expr) : "nobody",
    ...(prog.tenant ? { place: placeText(prog, effect.place) } : {}),
    changes: [...changes].sort(),
    calls: [...calls].sort(),
    schedules,
    copies: effect.reads.map((read) => (read.key ? `${read.name}[${showExpr(read.key)}]` : read.name)),
    reads,
    writes,
    sends,
    forgets,
    declassifies,
    from: [],
  };
}

export function programMap(prog: Program): ProgramMap {
  // The built-in `forget` is the language's, and is said once with what it does, not as an effect of the program.
  const effects = [...prog.effects.values()].filter((effect) => effect.name !== "forget").map((effect) => effectMap(prog, effect));
  const byName = new Map(effects.map((effect) => [effect.name, effect]));
  const from = (name: string, who: string) => {
    const found = byName.get(name);
    if (found && !found.from.includes(who)) found.from.push(who);
  };
  const screens: ScreenMap[] = [...prog.screens.values()].map((screen) => {
    const calls = screenCalls(screen.ui);
    for (const call of calls) from(call, `screen ${screen.name}`);
    const reads = prog.reads.get(screen.name);
    const runs = new Set<string>();
    eachUi(screen.ui, (node) => {
      if (node.k === "widget") runs.add(`${node.name.slice(node.name.lastIndexOf(".") + 1)}, ${prog.widgets.get(node.name)?.path ?? node.address}`);
    });
    const members = membersText(prog, screen);
    const allow = screen.allow ? showExpr(screen.allow) : null;
    return { name: screen.name, allow: members ? (allow ? `${members}, when ${allow}` : members) : (allow ?? "anyone"), ...(runs.size ? { runs: [...runs].sort() } : {}), shows: [...new Set([...(reads ? reads.keys() : []), ...[...prog.totals.values()].filter((total) => total.screen === screen.name).map((total) => `the ${total.expr.agg} of ${total.flow}`)])].sort(), calls };
  });
  for (const effect of effects) {
    for (const call of effect.calls) from(call, `effect ${effect.name}`);
  }
  for (const effect of prog.effects.values()) {
    const visit = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "after" && !stmt.exec) from(stmt.name, `after, from ${effect.name}`);
        if (stmt.k === "after" && stmt.then) from(stmt.then.name, `then, from ${effect.name}`);
        if (stmt.k === "after" && stmt.compensate) from(stmt.compensate.name, `else, from ${effect.name}`);
        for (const block of innerBlocks(stmt)) visit(block);
      }
    };
    visit(effect.body);
  }
  const clock = prog.everies.map((every) => {
    const when = every.daily ? `every day at ${String(Math.floor(every.daily.minute / 60)).padStart(2, "0")}:${String(every.daily.minute % 60).padStart(2, "0")} in ${every.daily.zone}` : `every ${every.ms} ms`;
    from(every.name, "the clock");
    return `${every.name}(${every.args.map(showExpr).join(", ")}) ${when}`;
  });
  const gates = prog.gates.map((gate) => {
    for (const call of gate.calls) from(call.name, `gate ${gate.name}`);
    return `${gate.name}: a message signed with ${gate.secret}, key ${gate.key}, runs ${gate.calls.map((call) => call.name).join(", ")}`;
  });
  const state: StateMap[] = [...prog.shared.values()].map((shared) => ({
    name: shared.name,
    type: initText(shared),
    changedBy: effects.filter((effect) => effect.changes.some((change) => change === shared.name || change.startsWith(`${shared.name} (`))).map((effect) => effect.name),
    // A collection is shown through its flows, each of which a screen names.
    shownOn: screens.flatMap((screen) => [
      ...(screen.shows.includes(shared.name) ? [screen.name] : []),
      ...[...prog.flows.values()].filter((flow) => flow.collection === shared.name && screen.shows.includes(flow.name)).map((flow) => `${screen.name}, through ${flow.name}`),
    ]),
  }));
  const flows: FlowMap[] = [...prog.flows.values()].map((flow) => {
    const kept = keptText(prog, flow.collection);
    const own = flow.where ? showExpr(flow.where) : null;
    return { name: flow.name, of: flow.collection, view: flow.view, where: kept ? (own ? `${kept}, and ${own}` : kept) : (own ?? "every row") };
  });
  const records: RecordMap[] = [...prog.records.values()]
    .map((record) => ({ name: record.name, personal: record.fields.filter((field) => field.personal).map((field) => `${field.name} of ${field.personal}`) }))
    .filter((record) => record.personal.length > 0);
  const connections = prog.secrets.filter((secret) => secret.source !== "env").map((secret) => `${secret.name}: ${secret.source}${secret.file ? ` ${secret.file}` : secret.env && secret.source !== "connect" ? `, address in ${secret.env}` : ""}`);
  for (const effect of effects) effect.from.sort();
  const views: ViewMap[] = [...prog.views.values()].map((view) => ({ name: view.name, of: view.of, fields: viewFields(view), allow: view.allow ? showExpr(view.allow) : "anyone" }));
  const invariants = prog.invariants.map((rule) => rule.text);
  return { effects, state, records, fields: fieldMaps(prog), screens, flows, views, clock, gates, connections, invariants, guarantees: guaranteesOf(prog, screens, state) };
}

// Where each value of the program can go, as the compiler enforces it: each field of a record, through which views
// and to whom, or nowhere; each shared value, to which screens, or none; each secret, to no window. A sentence changes
// only when where a value can go changes, so `--diff` shows a review exactly that.
function guaranteesOf(prog: Program, screens: ScreenMap[], state: StateMap[]): string[] {
  const out: string[] = [...tenantGuarantees(prog)];
  // Who a relation lets in changes as its rows do, so a review reads which effects write them.
  for (const relation of prog.relations.values()) {
    const by = state.find((one) => one.name === relation.collection)?.changedBy ?? [];
    const role = relation.role ? ", with its role" : "";
    out.push(`relation ${relation.name} ties a person to a ${relation.record} by a row of ${relation.collection} that names it by ${relation.by}${role}; ${by.length ? `it changes as ${by.join(", ")} write ${relation.collection}` : `no effect writes ${relation.collection}`}`);
  }
  for (const record of prog.records.values()) {
    for (const item of record.fields) {
      const readers = readersOf(prog, record, item);
      const reaches = readers.length ? `reaches ${readers.join("; ")}, and no one else` : "reaches no window and no other effect";
      const kept = `${item.purposes ? `, kept for ${item.purposes.join(", ")}` : ""}${item.keep !== undefined ? `${item.purposes ? "" : ", kept"} for ${showDuration(item.keep)}` : ""}`;
      out.push(`${record.name}.${item.name}${item.personal ? ` is personal data of ${item.personal}${kept}, which forget clears; it` : ""} ${reaches}`);
    }
  }
  for (const shared of prog.shared.values()) {
    if (shared.type?.name === "List" || shared.init.k === "list") continue;
    const shownOn = screens.filter((screen) => screen.shows.includes(shared.name)).map((screen) => screen.name);
    out.push(shownOn.length ? `${shared.name} reaches the windows of ${shownOn.join(", ")}, and no other` : `${shared.name} reaches no window`);
  }
  // What goes to another system leaves the server: forget does not clear it there.
  for (const send of prog.sends) {
    const what = send.fields.length ? send.fields.join(", ") : "a person's data it is given";
    out.push(`${send.effect} sends ${what} to ${systemText(prog, send.system)}, for ${send.purpose}`);
  }
  for (const screen of screens) for (const runs of screen.runs ?? []) out.push(`screen ${screen.name} runs ${runs.slice(runs.indexOf(", ") + 2)}, which reads only what it is given and reaches nothing of the page or the server`);
  for (const secret of prog.secrets) out.push(`secret ${secret.name} reaches no window and no log`);
  return out;
}

// Who receives a field of a record, and through what, as the compiler enforces it: each view's readers through each
// flow of it, a copy a view reads from a replica, a total, and the effect a message goes to. A view no flow shows
// reaches no one. The record of processing names the same recipients.
export function readersOf(prog: Program, record: Item & { k: "record" }, item: Field): string[] {
  const to = (allow: SExpr | null) => (!allow || (allow.k === "name" && allow.n === "anyone") ? "anyone" : `whoever ${showExpr(allow)} lets in`);
  const rowsOf = (view: string) => [...prog.flows.values()].filter((flow) => flow.view === view).map((flow) => `flow ${flow.name}${flow.where ? ` (rows where ${showExpr(flow.where)})` : ""}`);
  const ways = new Map<string, Set<string>>();
  const way = (reader: string, through: string) => ways.set(reader, (ways.get(reader) ?? new Set()).add(through));
  for (const view of prog.views.values()) {
    if (view.of !== record.name || !view.fields.includes(item.name)) continue;
    for (const rows of rowsOf(view.name)) for (const reader of fieldReaders(prog, view, item)) way(reader ?? to(view.allow), rows);
  }
  for (const view of prog.views.values()) {
    for (const lookup of view.lookups) {
      if (replicaRecord(prog, lookup.replica) !== record.name || lookup.field !== item.name) continue;
      for (const rows of rowsOf(view.name)) way(to(view.allow), `a copy in ${rows}`);
    }
  }
  for (const total of prog.totals.values()) {
    const flow = prog.flows.get(total.flow);
    const view = flow ? prog.views.get(flow.view) : undefined;
    if (!flow || view?.of !== record.name) continue;
    let read = false;
    walkExpr(total.expr.body, (e) => {
      if (e.k === "field" && e.a.k === "name" && e.a.n === total.expr.item && e.name === item.name) read = true;
    });
    if (read) way(to(view.allow), `the ${total.expr.agg} of flow ${flow.name}, and not row by row`);
  }
  for (const message of prog.messages.values()) if (message.of === record.name && message.fields.includes(item.name)) way(`the effect message ${message.name} goes to`, "the message");
  for (const send of prog.sends) if (send.fields.includes(`${record.name}.${item.name}`)) way(systemText(prog, send.system), `effect ${send.effect}, for ${send.purpose}`);
  // By their characters, the same on every system: the order of a language would follow the system.
  return [...ways].sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)).map(([reader, through]) => (reader.startsWith("the effect") ? reader : `${reader}, through ${[...through].sort().join(", ")}`));
}

// Whom a field of a view reaches besides whoever its `allow` lets in: the person whose it is, or whom the view gives
// it to, and the people a relation the view names ties to its row; null for whoever the allow lets in.
export function fieldReaders(prog: Program, view: Item & { k: "view" }, item: Field): (string | null)[] {
  const owner = fieldOwner(view, item);
  const tied = tiedReaders(prog, view, item);
  const out = [...(owner ? [`the person ${owner} names`] : []), ...(tied ? [tied] : [])];
  return out.length ? out : [null];
}

// The person a field is of, or whom a view gives it to.
export function fieldOwner(view: Item & { k: "view" }, item: Field): string | undefined {
  const owned = view.owned.find((one) => one.name === item.name);
  return item.personal ?? (owned && !owned.relation ? owned.to : undefined);
}

// Whom a view shows a person's value to besides that person, or a field to by a relation of its row: `the person
// teacher names`, or `the people teachers ties to the Course course names`.
export function tiedReaders(prog: Program, view: Item & { k: "view" }, item: Field): string | undefined {
  const owned = view.owned.find((one) => one.name === item.name);
  if (!owned) return undefined;
  if (!owned.relation) return item.personal ? `the person ${owned.to} names` : undefined;
  const relation = prog.relations.get(owned.relation);
  return `the people ${owned.relation.slice(owned.relation.lastIndexOf(".") + 1)} ties to the ${relation?.record ?? "row"} ${owned.to} names`;
}

// Who sees each field of each record, and through what: a view, and the flows and screens that show it; a total a
// screen receives; a view that reads it from a replica; a message that carries it out of the module.
function fieldMaps(prog: Program): FieldMap[] {
  const seen = new Map<string, string[]>();
  const add = (record: string, field: string, line: string) => {
    const key = `${record}.${field}`;
    const lines = seen.get(key) ?? [];
    if (!lines.includes(line)) lines.push(line);
    seen.set(key, lines);
  };
  // Who a condition lets in, as the map says it: anyone, or when the condition holds.
  const who = (allow: SExpr | null) => (!allow || (allow.k === "name" && allow.n === "anyone") ? "anyone" : `when ${showExpr(allow)}`);
  const shownOn = (flow: string) => [...prog.screens.values()].filter((screen) => prog.reads.get(screen.name)?.has(flow)).map((screen) => (who(screen.allow) === "anyone" ? screen.name : `${screen.name}, open ${who(screen.allow)}`));
  const totalsOf = (flow: string) => [...prog.totals.values()].filter((total) => total.flow === flow);
  for (const view of prog.views.values()) {
    const record = prog.records.get(view.of);
    if (!record) continue;
    const to = who(view.allow);
    const flows = [...prog.flows.values()].filter((flow) => flow.view === view.name);
    const where = (field: string, through: string) => {
      // A field that is a person's, or that a view gives only to its owner, reaches only the window of that person,
      // and of the people a relation the view names ties to its row.
      const found = record.fields.find((item) => item.name === field);
      const readers = found ? fieldReaders(prog, view, found) : [null];
      const reader = readers.includes(null) ? to : `only ${readers.join(" and ")}`;
      if (!flows.length) return [`${reader}, through ${through}, which no flow shows`];
      return flows.map((flow) => {
        const screens = shownOn(flow.name);
        const rows = flow.where ? `, rows where ${showExpr(flow.where)}` : "";
        return `${reader}, through ${through} and flow ${flow.name}${rows}${screens.length ? ` on ${screens.join(", ")}` : ", which no screen shows"}`;
      });
    };
    for (const field of view.fields) for (const line of where(field, `view ${view.name}`)) add(record.name, field, line);
    for (const lookup of view.lookups) {
      const rows = replicaRecord(prog, lookup.replica);
      if (rows) for (const line of where(lookup.name, `view ${view.name} as ${lookup.name}, a copy read from ${lookup.replica}`)) add(rows, lookup.field, line);
    }
    // A total reads its fields over every row a window may see, and the window receives the one value.
    for (const flow of flows) {
      for (const total of totalsOf(flow.name)) {
        const parts = [total.expr.body, ...(total.expr.where ? [total.expr.where] : [])];
        for (const part of parts) {
          walkExpr(part, (e) => {
            if (e.k === "field" && e.a.k === "name" && e.a.n === total.expr.item) add(record.name, e.name, `${to}, as the ${total.expr.agg} of ${flow.name} on ${total.screen}, and not row by row`);
          });
        }
      }
    }
  }
  for (const message of prog.messages.values()) {
    const record = prog.records.get(message.of);
    if (!record) continue;
    const senders = [...prog.effects.values()].filter((effect) => {
      let sends = false;
      walkStmts(effect.body, (e) => {
        if (e.k === "call" && e.name === message.name) sends = true;
      });
      return sends;
    });
    for (const field of message.fields) {
      add(record.name, field, `the effect a message ${message.name} goes to${senders.length ? `, sent by ${senders.map((effect) => effect.name).join(", ")}` : ", which nothing sends"}`);
    }
  }
  const out: FieldMap[] = [];
  for (const record of prog.records.values()) {
    for (const field of record.fields) {
      const name = `${record.name}.${field.name}`;
      out.push({ name, ...(field.personal ? { personal: field.personal } : {}), seen: (seen.get(name) ?? []).sort() });
    }
  }
  return out;
}

// The line of one field, as the map says it, or undefined when the program has no such field.
export function fieldLine(map: ProgramMap, name: string): string | undefined {
  const field = map.fields.find((item) => item.name === name);
  if (!field) return undefined;
  const whose = field.personal ? `personal data of ${field.personal}; ` : "";
  return `- ${field.name}: ${whose}${field.seen.length ? `seen by ${field.seen.join("; ")}` : "no window sees it"}`;
}

function list(label: string, items: string[]): string[] {
  return items.length ? [`  ${label}: ${items.join("; ")}`] : [];
}

// The fields of a view as it is written: one that reaches only its owner says whose, and one read from a replica
// says which.
function viewFields(view: Item & { k: "view" }): string[] {
  const owners = new Map(view.owned.map((item) => [item.name, showOwned(item)]));
  const shown = view.fields.map((name) => (owners.has(name) ? `${name} to ${owners.get(name)}` : name));
  const copied = view.lookups.map((lookup) => `${lookup.name} = ${lookup.replica}[${lookup.key}].${lookup.field}, a copy that may be old`);
  return [...shown, ...copied];
}

// The map as a person reads it.
// One effect as the map says it: its header, then who may call it and what it does, each line indented.
export function effectText(effect: EffectMap): string[] {
  const out = [`- ${effect.name}(${effect.params.join(", ")})${effect.result ? ` -> ${effect.result}` : ""}`];
  out.push(`  allowed when: ${effect.allow}`);
  if (effect.place) out.push(`  runs: ${effect.place}`);
  out.push(...list("run by", effect.from.length ? effect.from : ["a window or skelpy call"]));
  out.push(...list("changes", effect.changes));
  out.push(...list("calls", effect.calls));
  out.push(...list("schedules", effect.schedules));
  out.push(...list("reads a copy that may be old", effect.copies));
  out.push(...list("reads from a database", effect.reads));
  out.push(...list("writes to a database", effect.writes));
  out.push(...list("sends to another system", effect.sends ?? []));
  if (effect.forgets) out.push("  forgets a person");
  if (effect.declassifies) out.push("  declassifies a value");
  if (!effect.changes.length && !effect.schedules.length && !effect.writes.length && !effect.forgets && !effect.calls.length) out.push("  changes nothing");
  return out;
}

export function mapText(map: ProgramMap): string {
  const out: string[] = [];
  out.push("Effects");
  for (const effect of map.effects) out.push(...effectText(effect));
  out.push("", "State");
  for (const item of map.state) {
    out.push(`- ${item.name}: ${item.type}`);
    out.push(`  changed by: ${item.changedBy.length ? item.changedBy.join(", ") : "nothing"}`);
    out.push(`  shown on: ${item.shownOn.length ? item.shownOn.join(", ") : "no screen"}`);
  }
  if (map.flows.length) {
    out.push("", "Flows");
    for (const flow of map.flows) out.push(`- ${flow.name}: rows of ${flow.of} through the view ${flow.view}, where ${flow.where}`);
  }
  if (map.views.length) {
    out.push("", "Views");
    for (const view of map.views) out.push(`- ${view.name} of ${view.of}: ${view.fields.join(", ")}; to ${view.allow}`);
  }
  if (map.records.length) {
    out.push("", "Personal data");
    for (const record of map.records) out.push(`- ${record.name}: ${record.personal.join(", ")}`);
  }
  if (map.fields.length) {
    out.push("", "Who sees each field");
    for (const field of map.fields) out.push(fieldLine(map, field.name)!);
  }
  out.push("", "Screens");
  for (const screen of map.screens) {
    out.push(`- ${screen.name}, open to: ${screen.allow}`);
    out.push(...list("shows", screen.shows));
    out.push(...list("runs code that is not Skelpy's, in a frame of its own, given only its props", screen.runs ?? []));
    out.push(...list("calls", screen.calls));
  }
  if (map.clock.length) out.push("", "The clock", ...map.clock.map((line) => `- ${line}`));
  if (map.gates.length) out.push("", "Gates", ...map.gates.map((line) => `- ${line}`));
  if (map.connections.length) out.push("", "Databases", ...map.connections.map((line) => `- ${line}`));
  if (map.invariants.length) out.push("", "Invariants", ...map.invariants.map((line) => `- ${line}`));
  if (map.guarantees.length) out.push("", "Guarantees", ...map.guarantees.map((line) => `- ${line}`));
  return out.join("\n");
}

// What changed between two maps, one line for each change, as a person reviewing a change reads it.
export function diffMaps(before: ProgramMap, after: ProgramMap): string[] {
  const out: string[] = [];
  const compare = <T extends { name: string }>(kind: string, a: T[], b: T[], fields: (keyof T)[]) => {
    const old = new Map(a.map((item) => [item.name, item]));
    const now = new Map(b.map((item) => [item.name, item]));
    for (const [name, item] of now) {
      const was = old.get(name);
      if (!was) {
        out.push(`+ ${kind} ${name}${"allow" in item ? `, allowed when ${String(item.allow)}` : ""}`);
        continue;
      }
      for (const field of fields) {
        const x = JSON.stringify(was[field]);
        const y = JSON.stringify(item[field]);
        if (x === y) continue;
        if (Array.isArray(was[field]) && Array.isArray(item[field])) {
          const gone = (was[field] as string[]).filter((v) => !(item[field] as string[]).includes(v));
          const added = (item[field] as string[]).filter((v) => !(was[field] as string[]).includes(v));
          for (const v of added) out.push(`~ ${kind} ${name}: ${String(field)} + ${v}`);
          for (const v of gone) out.push(`~ ${kind} ${name}: ${String(field)} - ${v}`);
        } else out.push(`~ ${kind} ${name}: ${String(field)} was ${String(was[field])}, is ${String(item[field])}`);
      }
    }
    for (const name of old.keys()) if (!now.has(name)) out.push(`- ${kind} ${name}`);
  };
  compare("effect", before.effects, after.effects, ["allow", "params", "result", "from", "changes", "calls", "schedules", "copies", "reads", "writes", "sends", "forgets", "declassifies"]);
  compare("state", before.state, after.state, ["type", "changedBy", "shownOn"]);
  compare("record", before.records, after.records, ["personal"]);
  compare("field", before.fields ?? [], after.fields ?? [], ["personal", "seen"]);
  compare("screen", before.screens, after.screens, ["allow", "shows", "calls", "runs"]);
  compare("flow", before.flows, after.flows, ["of", "view", "where"]);
  compare("view", before.views, after.views, ["of", "fields", "allow"]);
  const lists = (kind: string, a: string[], b: string[]) => {
    for (const v of b) if (!a.includes(v)) out.push(`+ ${kind} ${v}`);
    for (const v of a) if (!b.includes(v)) out.push(`- ${kind} ${v}`);
  };
  lists("clock", before.clock, after.clock);
  lists("gate", before.gates, after.gates);
  lists("database", before.connections, after.connections);
  lists("invariant", before.invariants ?? [], after.invariants ?? []);
  lists("guarantee", before.guarantees ?? [], after.guarantees ?? []);
  return out;
}
