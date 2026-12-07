// `skelpy map`: the rules of a program in its own words, computed from the program. Who may call each effect, what
// it changes, what it schedules, what it reads from a database and writes to one; which effects change each piece
// of state and which screens show it; whose personal data each field is. A person who reads the logic of a program
// and not its code reads this, and `diffMaps` says what a change to the program changed in it.
import { showType, showExpr } from "../syntax/show.ts";
import type { Program } from "../check/program.ts";
import type { Action, Ui } from "../syntax/ui.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import { eachUi, innerBlocks, walkStmts } from "../check/walk.ts";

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
  forgets: boolean;
  declassifies: boolean;
  // Who runs it besides a window: a screen's button or input, the clock, a gate, another effect.
  from: string[];
};

export type StateMap = { name: string; type: string; changedBy: string[]; shownOn: string[] };
// A flow: the rows of a collection a screen shows, through a view, to whom its condition lets see them.
export type FlowMap = { name: string; of: string; view: string; where: string };
// A view: the fields of a record that a window receives through it, and to whom.
export type ViewMap = { name: string; of: string; fields: string[]; allow: string };
export type RecordMap = { name: string; personal: string[] };
export type ScreenMap = { name: string; allow: string; shows: string[]; calls: string[] };
export type ProgramMap = {
  effects: EffectMap[];
  state: StateMap[];
  records: RecordMap[];
  screens: ScreenMap[];
  flows: FlowMap[];
  views: ViewMap[];
  clock: string[];
  gates: string[];
  connections: string[];
  // The rules of the state, as they are written: what the tests and a simulation check after each step.
  invariants: string[];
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
    if (node.k === "button") action(node.action);
    if (node.k === "input") for (const call of [node.call, node.else]) if (call) out.push(call.name);
  });
  return [...new Set(out)];
}

function effectMap(effect: Item & { k: "effect" }): EffectMap {
  const allow = effect.body.find((stmt) => stmt.k === "allow");
  const changes = new Set<string>();
  const calls = new Set<string>();
  const schedules: string[] = [];
  const reads: string[] = [];
  const writes: string[] = [];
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
      reads.push(`${e.recv.n}: ${sql?.k === "text" ? sql.s.trim().replace(/\s+/g, " ") : "?"}`);
    }
  });
  return {
    name: effect.name,
    params: effect.params.filter((param) => !param.secret).map((param) => `${param.personal ? `personal ${param.name} of ${param.personal}` : param.name}: ${showType(param.type)}`),
    ...(effect.ret ? { result: showType(effect.ret) } : {}),
    allow: allow && allow.k === "allow" ? showExpr(allow.expr) : "nobody",
    changes: [...changes].sort(),
    calls: [...calls].sort(),
    schedules,
    copies: effect.reads.map((read) => (read.key ? `${read.name}[${showExpr(read.key)}]` : read.name)),
    reads,
    writes,
    forgets,
    declassifies,
    from: [],
  };
}

export function programMap(prog: Program): ProgramMap {
  // The built-in `forget` is the language's, and is said once with what it does, not as an effect of the program.
  const effects = [...prog.effects.values()].filter((effect) => effect.name !== "forget").map(effectMap);
  const byName = new Map(effects.map((effect) => [effect.name, effect]));
  const from = (name: string, who: string) => {
    const found = byName.get(name);
    if (found && !found.from.includes(who)) found.from.push(who);
  };
  const screens: ScreenMap[] = [...prog.screens.values()].map((screen) => {
    const calls = screenCalls(screen.ui);
    for (const call of calls) from(call, `screen ${screen.name}`);
    const reads = prog.reads.get(screen.name);
    return { name: screen.name, allow: screen.allow ? showExpr(screen.allow) : "anyone", shows: [...new Set([...(reads ? reads.keys() : []), ...[...prog.totals.values()].filter((total) => total.screen === screen.name).map((total) => `the ${total.expr.agg} of ${total.flow}`)])].sort(), calls };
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
  const flows: FlowMap[] = [...prog.flows.values()].map((flow) => ({ name: flow.name, of: flow.collection, view: flow.view, where: flow.where ? showExpr(flow.where) : "every row" }));
  const records: RecordMap[] = [...prog.records.values()]
    .map((record) => ({ name: record.name, personal: record.fields.filter((field) => field.personal).map((field) => `${field.name} of ${field.personal}`) }))
    .filter((record) => record.personal.length > 0);
  const connections = prog.secrets.filter((secret) => secret.source !== "env").map((secret) => `${secret.name}: ${secret.source}${secret.file ? ` ${secret.file}` : secret.env && secret.source !== "connect" ? `, address in ${secret.env}` : ""}`);
  for (const effect of effects) effect.from.sort();
  const views: ViewMap[] = [...prog.views.values()].map((view) => ({ name: view.name, of: view.of, fields: viewFields(view), allow: view.allow ? showExpr(view.allow) : "anyone" }));
  const invariants = prog.invariants.map((rule) => rule.text);
  return { effects, state, records, screens, flows, views, clock, gates, connections, invariants };
}

function list(label: string, items: string[]): string[] {
  return items.length ? [`  ${label}: ${items.join("; ")}`] : [];
}

// The fields of a view as it is written: one that reaches only its owner says whose, and one read from a replica
// says which.
function viewFields(view: Item & { k: "view" }): string[] {
  const owners = new Map(view.owned.map((item) => [item.name, item.to]));
  const shown = view.fields.map((name) => (owners.has(name) ? `${name} to ${owners.get(name)}` : name));
  const copied = view.lookups.map((lookup) => `${lookup.name} = ${lookup.replica}[${lookup.key}].${lookup.field}, a copy that may be old`);
  return [...shown, ...copied];
}

// The map as a person reads it.
export function mapText(map: ProgramMap): string {
  const out: string[] = [];
  out.push("Effects");
  for (const effect of map.effects) {
    out.push(`- ${effect.name}(${effect.params.join(", ")})${effect.result ? ` -> ${effect.result}` : ""}`);
    out.push(`  allowed when: ${effect.allow}`);
    out.push(...list("run by", effect.from.length ? effect.from : ["a window or skelpy call"]));
    out.push(...list("changes", effect.changes));
    out.push(...list("calls", effect.calls));
    out.push(...list("schedules", effect.schedules));
    out.push(...list("reads a copy that may be old", effect.copies));
    out.push(...list("reads from a database", effect.reads));
    out.push(...list("writes to a database", effect.writes));
    if (effect.forgets) out.push("  forgets a person");
    if (effect.declassifies) out.push("  declassifies a value");
    if (!effect.changes.length && !effect.schedules.length && !effect.writes.length && !effect.forgets && !effect.calls.length) out.push("  changes nothing");
  }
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
  out.push("", "Screens");
  for (const screen of map.screens) {
    out.push(`- ${screen.name}, open to: ${screen.allow}`);
    out.push(...list("shows", screen.shows));
    out.push(...list("calls", screen.calls));
  }
  if (map.clock.length) out.push("", "The clock", ...map.clock.map((line) => `- ${line}`));
  if (map.gates.length) out.push("", "Gates", ...map.gates.map((line) => `- ${line}`));
  if (map.connections.length) out.push("", "Databases", ...map.connections.map((line) => `- ${line}`));
  if (map.invariants.length) out.push("", "Invariants", ...map.invariants.map((line) => `- ${line}`));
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
  compare("effect", before.effects, after.effects, ["allow", "params", "result", "from", "changes", "calls", "schedules", "copies", "reads", "writes", "forgets", "declassifies"]);
  compare("state", before.state, after.state, ["type", "changedBy", "shownOn"]);
  compare("record", before.records, after.records, ["personal"]);
  compare("screen", before.screens, after.screens, ["allow", "shows", "calls"]);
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
  return out;
}
