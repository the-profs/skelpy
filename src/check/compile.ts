import { makesWithTies, settleRelations } from "./relation.ts";
import { checkTenantScreens, settleTenant } from "./tenant.ts";
import { checkPurposes } from "./purpose.ts";
import { CompileError, CompileErrors, fail, type Span } from "../errors/errors.ts";
import { parse, type Item, type Stmt } from "../syntax/parser.ts";
import { analyzeEffect, showIdentity } from "./effect/effects.ts";
import { checkCrossings, checkPayload } from "./effect/payload.ts";
import { checkOwned, checkPersonal } from "./personal.ts";
import type { Program } from "./program.ts";
import { checkLookups, checkReads } from "./effect/replica.ts";
import { checkMigrates } from "./schema.ts";
import { innerBlocks, walkItem, walkStmts } from "./walk.ts";
import { checkComponents, derive, expandUi } from "./ui/expand.ts";
import { checkValueExpr, isDatabase, waitsOn } from "./expr.ts";
import { checkPure, propagateServerPures } from "./pure.ts";
import { checkFlow, checkScreen } from "./ui/screen.ts";
import { checkMarkup } from "./ui/markup.ts";
import { checkTypes } from "./types.ts";
import { linkModules } from "./modules.ts";
import { checkShapes } from "./shapes.ts";

// Every program has one effect it does not write: `forget`, which the operator runs to forget a person, as
// `skelpy forget` does. It is the statement `forget` behind `allow caller == operator`, so it commits as any
// effect does. `forget` is a keyword, so a program cannot declare an effect of that name.
function operatorForget(): Item & { k: "effect" } {
  const item = parse("effect operator_forget(subject: Id) {\n  allow caller == operator\n  forget subject\n}")[0] as Item & { k: "effect" };
  return { ...item, name: "forget" };
}

// The passes run in phases. Inside a phase, a mistake in one item or one pass does not stop the others, so
// every mistake the phase finds is reported together; a phase runs only on what the phases before it accepted,
// so a later pass never reads a program that an earlier one refused.
// `linked` says that the items come from linkModules, which has resolved their names and checked them file by file.
// A program of one file is linked here.
export function compile(source: string, items: Item[], linked = false): Program {
  const found: CompileError[] = [];
  const attempt = (check: () => void) => {
    try {
      check();
    } catch (err) {
      if (err instanceof CompileErrors) found.push(...err.all);
      else if (err instanceof CompileError) found.push(err);
      else throw err;
    }
  };
  const settle = () => {
    if (found.length === 0) return;
    const seen = new Set<string>();
    const all = found.filter((err) => {
      const key = `${err.span.file ?? ""}:${err.span.line}:${err.span.col}:${err.reason}`;
      if (seen.has(key)) return false;
      seen.add(key);
      return true;
    });
    throw all.length === 1 ? all[0]! : new CompileErrors(all);
  };

  if (!linked) items = linkModules([{ path: "", items }]);
  // A screen or a component of a `.sky` file is written with the nodes of before 3.9, which a view replaces.
  for (const item of items) {
    if (item.k !== "old-screen" && item.k !== "old-component") continue;
    found.push(new CompileError(`${item.k === "old-screen" ? "screen" : "component"} ${item.name} is written with the nodes of Skelpy, and a screen or a component is a .skyview file`, item.span, "skelpy check --fix moves it to a view, with what it looked like"));
  }
  settle();
  items = [...items, operatorForget()];
  const prog = indexItems(items);
  attempt(() => settleTenant(prog, items));
  attempt(() => settleRelations(prog, items));
  settle();
  // The names the program's components and setups make, numbered from the first for each program.
  const made = { n: 0 };
  for (const item of [...prog.screens.values(), ...prog.components.values()]) attempt(() => derive(item, made));
  settle();
  attempt(() => checkComponents(prog));
  attempt(() => checkWas(prog));
  attempt(() => checkRetired(prog));
  settle();
  for (const screen of prog.screens.values()) {
    attempt(() => {
      screen.ui = expandUi(screen.ui, prog.components, made, 0, [], prog.widgets);
      // A screen's own values are kept as a component's are, around its nodes.
      const owns = (screen.own ?? []).flatMap((own) => (own.k === "own" ? [{ name: own.name, expr: own.expr }] : []));
      if (owns.length) screen.ui = [{ k: "given", component: screen.name, props: [], owns, children: screen.ui, span: screen.span }];
    });
  }
  attempt(() => checkRecords(prog));
  attempt(() => checkShapes(prog));
  attempt(() => checkSecrets(prog));
  settle();
  // What a pure reads is known before an effect that calls one is checked.
  for (const pure of prog.pures.values()) attempt(() => checkPure(prog, pure));
  settle();
  propagateServerPures(prog);
  attempt(() => checkEffects(prog));
  attempt(() => checkReplicas(prog));
  attempt(() => checkMessages(prog));
  for (const view of prog.views.values()) attempt(() => checkLookups(prog, view));
  for (const view of prog.views.values()) attempt(() => checkOwned(prog, view));
  for (const screen of prog.screens.values()) attempt(() => checkScreen(prog, screen));
  for (const screen of prog.screens.values()) attempt(() => checkMarkup(screen));
  attempt(() => checkTenantScreens(prog));
  attempt(() => checkMigrates(prog));
  for (const flow of prog.flows.values()) attempt(() => checkFlow(flow, prog));
  for (const item of items) attempt(() => walkItem(item, (e) => checkValueExpr(e, prog)));
  settle();
  checkTypes(prog, source);
  // What an effect says it reads of a copy is checked once a copy mixed with what it copies has been refused.
  for (const effect of prog.effects.values()) attempt(() => checkReads(prog, effect));
  settle();
  // What is personal is known by the kinds, so it is checked once the kinds are known.
  checkPersonal(prog);
  // A field's record is known once the kinds are, and with it what each use of a field is kept for.
  checkPurposes(prog);
  return prog;
}

// `was` names what the log knew. A name it gives is not a name of the program now, it is given once, and a
// declaration is not given its own name.
function checkWas(prog: Program) {
  const current = new Set(prog.items.flatMap((item) => ("name" in item && item.k !== "test" && item.k !== "every" ? [item.name] : [])));
  for (const item of prog.items) {
    if (!(item.k === "shared" || item.k === "effect" || item.k === "record" || item.k === "enum" || item.k === "secret" || item.k === "gate" || item.k === "screen") || !item.was) continue;
    for (const old of item.was) {
      if (old.implied && (old.name === item.name || current.has(old.name) || prog.renames.has(old.name))) continue;
      if (old.name === item.name) fail(old.span, `${item.name} is its own name, and was names one the log knew before`);
      if (current.has(old.name)) fail(old.span, `${old.name} is a name of the program now, and the log would read it as ${item.name}`, `rename the other one, or remove ${old.name} from was`);
      const claimed = prog.renames.get(old.name);
      if (claimed) fail(old.span, `${old.name} was already ${claimed}`, "a name of the log becomes one declaration");
      prog.renames.set(old.name, item.name);
      // An enum's tags were named by the module the enum was in: `Status was shop.Status` read `shop.Open` as its `Open`.
      if (item.k === "enum") {
        const before = old.name.includes(".") ? old.name.slice(0, old.name.lastIndexOf(".") + 1) : "";
        for (const tag of item.tags) {
          const own = tag.slice(tag.lastIndexOf(".") + 1);
          if (before + own !== tag && !current.has(before + own) && !prog.renames.has(before + own)) prog.renames.set(before + own, tag);
        }
      }
    }
  }
}

// `retired` names what the log knew and the program gave up: not a name of the program now, nor one a `was` reads
// as one, and each once.
function checkRetired(prog: Program) {
  const current = new Set(prog.items.flatMap((item) => ("name" in item && item.k !== "test" && item.k !== "every" ? [item.name] : [])));
  for (const item of prog.items) {
    if (item.k !== "retired") continue;
    for (const { name, span } of item.names) {
      if (current.has(name)) fail(span, `${name} is a name of the program, and retired names one the program gave up`, `remove ${name} from retired, or the declaration of ${name}`);
      const now = prog.renames.get(name);
      if (now) fail(span, `${name} is read as ${now}, by its was`, `remove ${name} from retired, or from the was of ${now}`);
      if (prog.retired.has(name)) fail(span, `${name} is already retired`);
      prog.retired.add(name);
    }
  }
}

function indexItems(items: Item[]): Program {
  const prog: Program = {
    items,
    shared: new Map(),
    records: new Map(),
    views: new Map(),
    messages: new Map(),
    pures: new Map(),
    effects: new Map(),
    screens: new Map(),
    flows: new Map(),
    enums: new Map(),
    tags: new Map(),
    migrates: [],
    everies: [],
    gates: [],
    secrets: [],
    purposes: new Map(),
    relations: new Map(),
    sends: [],
    widgets: new Map(),
    components: new Map(),
    version: new Map(),
    tests: [],
    invariants: [],
    pureKind: new Map(),
    renames: new Map(),
    retired: new Set(),
    windows: new Map(),
    reads: new Map(),
    totals: new Map(),
    types: new WeakMap(),
    styles: new Map(),
    assets: new Map(),
    sheets: [],
    fonts: [],
    texts: new Map(),
  };
  for (const item of items) {
    if (item.k === "texts" && item.set && item.table) prog.texts.set(item.set, { languages: [...item.table.keys()], table: item.table });
    if (item.k === "widget") prog.widgets.set(item.name, item);
    if ((item.k === "asset" || item.k === "sheet" || item.k === "widget") && item.address) {
      prog.assets.set(item.address, item.path);
      const list = item.k === "sheet" ? (item.role === "style" ? prog.sheets : prog.fonts) : null;
      if (list && !list.includes(item.address)) list.push(item.address);
    }
    if (item.k === "shared") prog.shared.set(item.name, item);
    if (item.k === "record") prog.records.set(item.name, item);
    if (item.k === "view") prog.views.set(item.name, item);
    if (item.k === "message") prog.messages.set(item.name, item);
    if (item.k === "pure") prog.pures.set(item.name, item);
    if (item.k === "effect") prog.effects.set(item.name, item);
    if (item.k === "screen") prog.screens.set(item.name, item);
    if (item.k === "flow") prog.flows.set(item.name, item);
    if (item.k === "enum") {
      prog.enums.set(item.name, item);
      for (const tag of item.tags) {
        if (!/^[A-Z][A-Za-z0-9_]*$/.test(tag.slice(tag.lastIndexOf(".") + 1))) fail(item.span, `tag ${tag} must be CapitalCase`);
        if (prog.tags.has(tag)) fail(item.span, `tag ${tag} is already declared`);
        prog.tags.set(tag, item.name);
      }
    }
    if (item.k === "migrate") prog.migrates.push(item);
    if (item.k === "every") prog.everies.push(item);
    if (item.k === "gate") prog.gates.push(item);
    if (item.k === "secret") prog.secrets.push(item);
    if (item.k === "purpose") prog.purposes.set(item.name, item);
    if (item.k === "component") prog.components.set(item.name, item);
    if (item.k === "test") prog.tests.push(item);
    if (item.k === "invariant") prog.invariants.push(item);
  }
  return prog;
}

// A record holds each record its fields name directly, and a value of it has to hold one of each. So a record
// that holds itself, by itself or through others, can never be made. A `List` or an `Option` may be empty, and
// ends the chain.
function checkRecords(prog: Program) {
  const holds = (name: string) => (prog.records.get(name)?.fields ?? []).filter((field) => prog.records.has(field.type.name));
  for (const record of prog.records.values()) {
    const path: string[] = [record.name];
    const seen = new Set<string>();
    const walk = (name: string, at: Span): void => {
      for (const field of holds(name)) {
        const next = field.type.name;
        if (next === record.name) {
          const chain = [...path, next].join(" -> ");
          fail(path.length === 1 ? field.type.span : at, path.length === 1 ? `${record.name} cannot contain itself` : `${record.name} contains itself: ${chain}`, "make one of the fields an Option or a List, or keep the Id of the other row");
        }
        if (seen.has(next)) continue;
        seen.add(next);
        path.push(next);
        walk(next, path.length === 2 ? field.type.span : at);
        path.pop();
      }
    };
    walk(record.name, record.span);
  }
}

// A secret parameter asks for a declared secret, which the server gives; it is not an argument. A secret's
// type keeps it from being stored or shown (types.ts). And a query waits on something outside, so an effect
// that queries does not also hold a transaction on shared state.
function checkSecrets(prog: Program) {
  // Each effect that waits, and what it waits for, said in its errors.
  const waiting = new Map<string, string>();
  for (const effect of prog.effects.values()) {
    for (const param of effect.params) {
      if (param.secret && !prog.secrets.some((secret) => secret.name === param.name)) {
        fail(param.span, `${param.name} is not a declared secret`, `declare it: secret ${param.name} = env("NAME") or connect("memory://${param.name}")`);
      }
    }
    const waits: { on: string; database: boolean }[] = [];
    let writes: Span | null = null;
    walkStmts(effect.body, (e) => {
      const on = waitsOn(prog, e);
      if (on) waits.push({ on: on.name, database: isDatabase(on.source) });
    });
    const queries = waits[0];
    const visit = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "write" || stmt.k === "drop") writes ??= stmt.span;
        for (const block of innerBlocks(stmt)) visit(block);
      }
    };
    visit(effect.body);
    if (queries && writes) fail(writes, `effect ${effect.name} ${queries.database ? "queries a secret" : `waits for ${queries.on}`} and writes shared state`, "a call that waits does not hold a transaction: write in another effect, run with after");
    if (queries) waiting.set(effect.name, queries.database ? "a database" : queries.on);
  }
  // A call that waits for a database is run again once its rows are there. What runs it must be able to wait for it:
  // a window, the operator, the clock. Inside another effect's transaction, in a message that is delivered once by
  // its key, or behind a gate, it could not.
  for (const effect of prog.effects.values()) {
    const visit = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "call" && waiting.has(stmt.name)) fail(stmt.span, `${stmt.name} waits for ${waiting.get(stmt.name)}, and an effect does not call it`, `run it with after, or call it from a window`);
        const waits = stmt.k === "after" && stmt.key ? [stmt.exec ? "" : stmt.name, stmt.then?.name ?? "", stmt.compensate?.name ?? ""].find((name) => waiting.has(name)) : undefined;
        if (waits) {
          fail(stmt.span, `${waits} waits for ${waiting.get(waits)}, and a message with a key does not run it`, "send the message to an effect that does not wait, and wait from a window or with after without a key");
        }
        for (const block of innerBlocks(stmt)) visit(block);
      }
    };
    visit(effect.body);
  }
  for (const gate of prog.gates) {
    for (const call of gate.calls) if (waiting.has(call.name)) fail(gate.span, `${call.name} waits for ${waiting.get(call.name)}, and a gate does not run it`, "let the gate's effect run it with after");
  }
}

// An effect outside any organisation that makes one writes the organisation and its first rows, each new: they are
// the one organisation's, which nothing else reaches before the call commits (check/tenant.ts says each row is of
// the organisation made). So they are one transaction, as a row is.
function makesOrganisation(prog: Program, effect: Item & { k: "effect" }, identities: Set<string>): boolean {
  const tenant = prog.tenant;
  if (!tenant || effect.place !== "outside") return false;
  const rows = [...identities].map((key) => ({ collection: key.slice(0, key.indexOf("\0")), who: key.slice(key.indexOf("\0") + 1) }));
  if (!rows.every((row) => row.who.startsWith("fresh:"))) return false;
  return rows.filter((row) => row.collection === tenant.collection).length === 1 && rows.every((row) => row.collection === tenant.collection || tenant.scoped.has(row.collection));
}

function checkEffects(prog: Program) {
  for (const effect of prog.effects.values()) {
    const first = effect.body[0];
    if (!first || first.k !== "allow") fail(effect.span, `effect ${effect.name} must start with allow`);
    const found = analyzeEffect(prog, effect);
    if (found.identities.size > 1 && !makesOrganisation(prog, effect, found.identities) && !makesWithTies(prog, effect, found.identities)) {
      const shown = [...found.identities].sort().map(showIdentity).join(" and ");
      fail(effect.span, `effect ${effect.name} touches ${shown}`);
    }
    for (const miss of found.missing) {
      const relation = [...prog.relations.values()].find((one) => one.collection === miss.name);
      fail(miss.span, `effect ${effect.name} must lock ${miss.name}`, relation ? `a relation's rows are read whole, as a count reads them: effect ${effect.name}(...) locks ${miss.name}` : undefined);
    }
    checkCrossings(effect, prog);
    checkPayload(effect, prog);
  }
}

function checkReplicas(prog: Program) {
  for (const shared of prog.shared.values()) {
    if (!shared.replicaOf) continue;
    if (shared.replicaOf === shared.name) fail(shared.span, `${shared.name} cannot copy itself`);
    const source = prog.shared.get(shared.replicaOf);
    if (!source) fail(shared.span, `unknown shared ${shared.replicaOf}`);
    if (source?.replicaOf) fail(shared.span, `${shared.replicaOf} is a replica`);
  }
}

// A view and a message are the two ways a row leaves the server, and each says who may have it and what of it.
function checkMessages(prog: Program) {
  for (const item of [...prog.views.values(), ...prog.messages.values()]) {
    if (!item.allow) fail(item.span, `${item.k} ${item.name} must allow`, `say who may ${item.k === "view" ? "see" : "have"} it: allow anyone, or allow owner == caller`);
    const record = prog.records.get(item.of);
    if (!record) fail(item.span, `unknown record ${item.of}`);
    for (const name of item.fields) {
      if (!record.fields.some((field) => field.name === name)) fail(item.span, `${name} is not a field of ${item.of}`);
    }
  }
}
