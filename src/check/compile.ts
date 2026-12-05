import { fail, type Span } from "../errors/errors.ts";
import { parse, type Item, type Stmt } from "../syntax/parser.ts";
import { analyzeEffect, showIdentity } from "./effect/effects.ts";
import { checkCrossings, checkPayload } from "./effect/payload.ts";
import { checkPersonal, personalField } from "./personal.ts";
import type { Program } from "./program.ts";
import { checkReplicas as checkReplicaFlows } from "./effect/replica.ts";
import { checkMigrates } from "./schema.ts";
import { walkExpr, walkItem, walkStmts } from "./walk.ts";
import { checkComponents, expandUi } from "./ui/expand.ts";
import { checkValueExpr } from "./expr.ts";
import { checkPure, propagateServerPures, pureIsClosed } from "./pure.ts";
import { checkFlow, checkPresenceStore, checkScreen } from "./ui/screen.ts";
import { checkTypes } from "./types.ts";
import { checkNames } from "./names.ts";
import { checkShapes } from "./shapes.ts";

// Every program has one effect it does not write: `forget`, which the operator runs to forget a person, as
// `skelpy forget` does. It is the statement `forget` behind `allow caller == operator`, so it commits as any
// effect does. `forget` is a keyword, so a program cannot declare an effect of that name.
function operatorForget(): Item & { k: "effect" } {
  const item = parse("effect operator_forget(subject: Id) {\n  allow caller == operator\n  forget subject\n}")[0] as Item & { k: "effect" };
  return { ...item, name: "forget" };
}

export function compile(source: string, items: Item[]): Program {
  checkNames(items);
  items = [...items, operatorForget()];
  const prog = indexItems(items);
  checkComponents(prog);
  for (const screen of prog.screens.values()) screen.ui = expandUi(screen.ui, prog.components, 0);
  checkRecords(prog);
  checkShapes(prog);
  checkSecrets(prog);
  // What a pure reads is known before an effect that calls one is checked.
  for (const pure of prog.pures.values()) checkPure(prog, pure);
  propagateServerPures(prog);
  checkEffects(prog);
  checkReplicas(prog);
  checkReplicaFlows(prog);
  checkMessages(prog);
  for (const screen of prog.screens.values()) checkScreen(prog, screen);
  checkPresenceStore(prog);
  checkMigrates(prog);
  checkPersonal(prog);
  for (const flow of prog.flows.values()) checkFlow(flow, prog);
  for (const item of items) walkItem(item, (e) => checkValueExpr(e, prog));
  checkTypes(prog, source);
  void source;
  return prog;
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
    components: new Map(),
    version: new Map(),
    tests: [],
    pureKind: new Map(),
    windows: new Map(),
    reads: new Map(),
  };
  for (const item of items) {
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
        if (!/^[A-Z][A-Za-z0-9_]*$/.test(tag)) fail(item.span, `tag ${tag} must be CapitalCase`);
        if (prog.tags.has(tag)) fail(item.span, `tag ${tag} is already declared`);
        prog.tags.set(tag, item.name);
      }
    }
    if (item.k === "migrate") prog.migrates.push(item);
    if (item.k === "every") prog.everies.push(item);
    if (item.k === "gate") prog.gates.push(item);
    if (item.k === "secret") prog.secrets.push(item);
    if (item.k === "component") prog.components.set(item.name, item);
    if (item.k === "test") prog.tests.push(item);
  }
  return prog;
}

function checkRecords(prog: Program) {
  for (const record of prog.records.values()) {
    for (const field of record.fields) {
      if (field.type.name === record.name) fail(field.type.span, `${record.name} cannot contain itself`);
    }
  }
}

// A secret parameter asks for a declared secret, which the server gives; it is not an argument. A secret's
// type keeps it from being stored or shown (types.ts). And a query waits on something outside, so an effect
// that queries does not also hold a transaction on shared state.
function checkSecrets(prog: Program) {
  for (const effect of prog.effects.values()) {
    for (const param of effect.params) {
      if (param.secret && !prog.secrets.some((secret) => secret.name === param.name)) {
        fail(param.span, `${param.name} is not a declared secret`, `declare it: secret ${param.name} = env("NAME") or connect("memory://${param.name}")`);
      }
    }
    let queries: Span | null = null;
    let writes: Span | null = null;
    walkStmts(effect.body, (e) => {
      if (e.k === "method" && e.name === "query") queries ??= e.span;
    });
    const visit = (stmts: Stmt[]) => {
      for (const stmt of stmts) {
        if (stmt.k === "write" || stmt.k === "drop") writes ??= stmt.span;
        if (stmt.k === "if") {
          visit(stmt.then);
          visit(stmt.else);
        }
        if (stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") visit(stmt.body);
      }
    };
    visit(effect.body);
    if (queries && writes) fail(writes, `effect ${effect.name} queries a secret and writes shared state`, "a call that waits does not hold a transaction: write in another effect, run with after");
  }
}

function checkEffects(prog: Program) {
  for (const effect of prog.effects.values()) {
    const first = effect.body[0];
    if (!first || first.k !== "allow") fail(effect.span, `effect ${effect.name} must start with allow`);
    const found = analyzeEffect(prog, effect);
    if (found.identities.size > 1) {
      const shown = [...found.identities].sort().map(showIdentity).join(" and ");
      fail(effect.span, `effect ${effect.name} touches ${shown}`);
    }
    for (const miss of found.missing) {
      fail(miss.span, `effect ${effect.name} must lock ${miss.name}`);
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
    // Who may see a row is not decided by what is personal in it, since the answer is seen by whoever asks.
    const personal = new Set(record.fields.filter((field) => field.personal).map((field) => field.name));
    walkExpr(item.allow, (e) => {
      const name = e.k === "name" ? e.n : e.k === "field" ? e.name : "";
      if (personal.has(name) || (e.k === "field" && personalField(prog, e.name))) {
        fail(e.span, `the allow of ${item.name} reads ${name}, which is personal`, "decide who may see a row by its owner, such as owner == caller");
      }
    });
  }
}
