import { fail } from "../errors/errors.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import { analyzeEffect, showIdentity } from "./effect/effects.ts";
import { checkCrossings, checkPayload } from "./effect/payload.ts";
import { checkPersonal } from "./personal.ts";
import type { Program } from "./program.ts";
import { checkReplica } from "./effect/replica.ts";
import { checkMigrates } from "./schema.ts";
import { walkItem, walkStmts } from "./walk.ts";
import { expandUi } from "./ui/expand.ts";
import { checkValueExpr } from "./expr.ts";
import { checkPure, propagateServerPures, pureIsClosed } from "./pure.ts";
import { checkFlow, checkPresenceStore, checkScreen } from "./ui/screen.ts";
import { checkTypes } from "./types.ts";

export function compile(source: string, items: Item[]): Program {
  const prog = indexItems(items);
  for (const screen of prog.screens.values()) screen.ui = expandUi(screen.ui, prog.components, 0);
  checkRecords(prog);
  checkSecrets(prog);
  // What a pure reads is known before an effect that calls one is checked.
  for (const pure of prog.pures.values()) checkPure(prog, pure);
  propagateServerPures(prog);
  checkEffects(prog);
  checkReplicas(prog);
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

function checkSecrets(prog: Program) {
  for (const effect of prog.effects.values()) {
    for (const param of effect.params) {
      if (!param.secret) continue;
      const leaks = (stmts: Stmt[]): boolean => stmts.some((stmt) =>
        (stmt.k === "write" && stmt.expr.k === "name" && stmt.expr.n === param.name)
        || (stmt.k === "if" && (leaks(stmt.then) || leaks(stmt.else)))
        || ((stmt.k === "at" || stmt.k === "gateCall" || stmt.k === "queueFull") && leaks(stmt.body)),
      );
      if (leaks(effect.body)) fail(param.span, "a secret cannot be stored");
    }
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
    // A pure that reads shared state would read what the effect has not locked, so only a pure of its
    // arguments alone may be called here.
    walkStmts(effect.body, (e) => {
      if ((e.k === "call" || e.k === "preview") && prog.pures.has(e.name) && !prog.effects.has(e.name) && !pureIsClosed(prog, e.name)) {
        fail(e.span, `${e.name} reads shared state: read it in the effect and pass it in`);
      }
    });
    checkCrossings(effect, prog);
    checkPayload(effect, prog);
    checkReplica(effect, prog);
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

function checkMessages(prog: Program) {
  for (const message of prog.messages.values()) {
    if (prog.views.has(message.name)) fail(message.span, `${message.name} is already a view`);
    if (!message.allow) fail(message.span, `message ${message.name} must allow`);
    const record = prog.records.get(message.of);
    if (!record) fail(message.span, `unknown record ${message.of}`);
    for (const name of message.fields) {
      if (!record?.fields.some((field) => field.name === name)) fail(message.span, `${name} is not a field of ${message.of}`);
    }
  }
}
