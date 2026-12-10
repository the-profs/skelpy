// Organisations kept apart (roadmap 5.1, docs/design/tenants.md). `tenant Company members Member` declares the
// boundary: each row of every other collection belongs to one organisation, by a field the compiler adds, named after
// the tenant, `company`, and fills in each record an effect makes with `tenant`, the organisation the call runs in.
// An effect runs inside one, and the server gives it only its rows; one that says `outside tenant` runs in none and
// may make one; one that says `across tenants` reads and writes every one, and is the operator's, the clock's, or a
// gate's. What would cross the boundary otherwise does not compile here, and what the server keeps apart is in
// runtime/tenant.ts.
import { CompileError, CompileErrors, type Span } from "../errors/errors.ts";
import type { SExpr } from "../syntax/expr.ts";
import type { Item, Stmt } from "../syntax/parser.ts";
import type { Program } from "./program.ts";
import { conjuncts, eachStmt, eachUi, mapChildExprs, mapStmtExprs, uiActions, walkExpr, walkStmts, walkUi } from "./walk.ts";

export type Tenant = {
  // The record of the organisations, the collection that keeps them, and it with its copies, whose rows are each an
  // organisation by its Id.
  record: string;
  collection: string;
  organisations: Set<string>;
  // The record of who belongs to one, `person: Id`, and its collection.
  members: string;
  membersCollection: string;
  // The field each row of an organisation holds: `company`.
  field: string;
  // The collections whose rows belong to an organisation, by the record of each.
  scoped: Map<string, string>;
};

export function settleTenant(prog: Program, items: Item[]) {
  const declared = items.filter((item): item is Item & { k: "tenant" } => item.k === "tenant");
  if (declared.length === 0) return;
  const errors: CompileError[] = [];
  const err = (span: Span, reason: string, help?: string) => errors.push(new CompileError(reason, span, help));
  const at = declared[0]!;
  for (const more of declared.slice(1)) err(more.span, "a program keeps one tenant apart", "remove it");
  const keptIn = (record: string) => [...prog.shared.values()].filter((shared) => !shared.replicaOf && (shared.type?.name === "List" && shared.type.arg?.name === record));
  const recordOf = (name: string) => prog.records.get(name);
  if (!recordOf(at.record)) err(at.span, `${at.record} is not a record, and a tenant is the record of the organisations`, `record ${at.record} { id: Id  name: Text }`);
  if (!recordOf(at.members)) err(at.span, `${at.members} is not a record, and a tenant names the record of who belongs to one`, `record ${at.members} { id: Id  person: Id }`);
  else if (!recordOf(at.members)!.fields.some((field) => field.name === "person" && field.type.name === "Id")) err(at.span, `${at.members} says who belongs to an organisation by person: Id, which it does not have`, `add person: Id to record ${at.members}`);
  const tenants = keptIn(at.record);
  const members = keptIn(at.members);
  if (recordOf(at.record) && tenants.length !== 1) err(at.span, `the organisations are kept in one collection, and ${at.record} is kept in ${tenants.length}`, `shared ${lower(at.record)}s: List[${at.record}] = []`);
  if (recordOf(at.members) && members.length !== 1) err(at.span, `who belongs to an organisation is kept in one collection, and ${at.members} is kept in ${members.length}`, `shared ${lower(at.members)}s: List[${at.members}] = []`);
  if (errors.length) throw errors.length === 1 ? errors[0]! : new CompileErrors(errors);

  const field = lower(at.record.slice(at.record.lastIndexOf(".") + 1));
  const scoped = new Map<string, string>();
  for (const shared of prog.shared.values()) {
    const source = shared.replicaOf ? prog.shared.get(shared.replicaOf) : shared;
    const record = source?.type?.name === "List" ? source.type.arg?.name : undefined;
    if (!record || !prog.records.has(record) || record === at.record) continue;
    scoped.set(shared.name, record);
  }
  // Each record kept by an organisation holds the field, once, which the program does not write.
  for (const record of new Set(scoped.values())) {
    const item = prog.records.get(record)!;
    if (item.fields.some((one) => one.name === field)) {
      err(item.span, `${record} has a field ${field}, which is the organisation each row belongs to, and the tenant adds it`, `remove ${field} from record ${record}: the server fills it`);
      continue;
    }
    item.fields.push({ name: field, type: { name: "Id", span: item.span }, implicit: true, span: item.span });
  }
  const organisations = new Set([tenants[0]!.name, ...[...prog.shared.values()].filter((shared) => shared.replicaOf === tenants[0]!.name).map((shared) => shared.name)]);
  prog.tenant = { record: at.record, collection: tenants[0]!.name, organisations, members: at.members, membersCollection: members[0]!.name, field, scoped };
  const tenant = prog.tenant;
  const isRow = (name: string) => tenant.scoped.has(name);
  const rowRecord = (name: string) => [...tenant.scoped.values()].includes(name);

  // A record an effect makes of an organisation's rows says nothing of the organisation: `tenant` fills it. One made
  // across organisations says which, since no one call is in one, and so does one made outside any, of the
  // organisation the effect makes.
  const fill = (e: SExpr, across: boolean, where: string): SExpr => {
    const inner = mapChildExprs(e, (child) => fill(child, across, where));
    if (inner.k !== "record" || !rowRecord(inner.name)) return inner;
    const given = inner.fields.find((one) => one.name === tenant.field);
    if (across) {
      if (!given) err(inner.span, `${inner.name} is made ${where}, so it says which organisation it belongs to`, `${inner.name} { ..., ${tenant.field}: id }`);
      return inner;
    }
    if (given) {
      err(given.at ?? inner.span, `${tenant.field} is the organisation the call runs in, which the server fills, and the program does not write`, `remove ${tenant.field}: ...`);
      return inner;
    }
    return { ...inner, fields: [...inner.fields, { name: tenant.field, value: { k: "name", n: "tenant", span: inner.span } }] };
  };
  const fillStmts = (body: Stmt[], across: boolean, where: string) => eachStmt(body, (stmt) => mapStmtExprs(stmt, (e) => fill(e, across, where)));

  for (const effect of prog.effects.values()) {
    if (effect.name === "forget") continue;
    const where = effect.place === "across" ? "across tenants" : effect.place === "outside" ? "outside any organisation" : "";
    fillStmts(effect.body, effect.place !== undefined, where || "inside one");
    // What each place may touch: inside one, its rows and its own organisation, and no value of the whole program.
    const writes = new Set<string>();
    const reads = new Set<string>();
    eachStmt(effect.body, (stmt) => {
      if (stmt.k === "write" || stmt.k === "drop") writes.add(stmt.path.root);
      const last = stmt.k === "write" ? stmt.path.steps.at(-1) : undefined;
      if (stmt.k === "write" && isRow(stmt.path.root) && last?.k === "field" && last.name === tenant.field) err(stmt.span, `${tenant.field} is the organisation a row belongs to, and a row is not moved to another`);
    });
    walkStmts(effect.body, (e) => {
      if (e.k === "name" && prog.shared.has(e.n)) reads.add(e.n);
    });
    if (!effect.place) {
      for (const name of writes) {
        if (!isRow(name) && !tenant.organisations.has(name)) err(effect.span, `effect ${effect.name} runs inside an organisation, and writes ${name}, which is the whole program's`, `effect ${effect.name}(...) across tenants, or outside tenant, if that is where it runs`);
      }
    }
    // Outside any, it reads no organisation's rows. One that makes an organisation writes its first rows with it, its
    // first member among them, each new and saying it is of the organisation made: all of them are that
    // organisation's, which no one else reaches before the call commits, so they are one transaction (rule 1).
    if (effect.place === "outside") {
      for (const name of reads) {
        if (isRow(name)) err(effect.span, `effect ${effect.name} runs outside any organisation, and reads ${name}, whose rows are an organisation's`, `read it in an effect that runs inside the organisation`);
      }
      const made = new Set<string>();
      eachStmt(effect.body, (stmt) => {
        const step = stmt.k === "write" ? stmt.path.steps[0] : undefined;
        if (stmt.k === "write" && stmt.path.root === tenant.collection && step?.k === "index" && step.i.k === "name") made.add(step.i.n);
      });
      walkStmts(effect.body, (e) => {
        if (e.k !== "record" || !rowRecord(e.name)) return;
        const given = e.fields.find((one) => one.name === tenant.field)?.value;
        if (given && !(given.k === "name" && made.has(given.n))) err(given.span, `a row made outside any organisation is of the organisation the effect makes, and ${tenant.field} names another`, made.size ? `${tenant.field}: ${[...made][0]}` : `make the organisation here: ${lower(tenant.collection)}[id] <- ${tenant.record} { id: id, ... }`);
      });
    }
    if (effect.place === "across") {
      const allow = effect.body.find((stmt) => stmt.k === "allow");
      const who = allow?.k === "allow" ? conjuncts(allow.expr).flatMap((part) => (part.k === "binop" && part.op === "==" ? [part.a, part.b] : [])).flatMap((side) => (side.k === "name" ? [side.n] : [])) : [];
      const gates = new Set(prog.gates.map((gate) => gate.name));
      if (!who.some((name) => name === "operator" || name === "clock" || gates.has(name))) err(effect.span, `effect ${effect.name} works across organisations, which only the operator, the clock, or a gate does`, `allow caller == operator`);
    }
    // An effect called in the same call runs in its place; a message sent across organisations names none to run in.
    const placeOf = (name: string) => prog.effects.get(name)?.place;
    const called = (name: string, span: Span) => {
      if (!prog.effects.has(name) || placeOf(name) === effect.place) return;
      err(span, `effect ${effect.name} runs ${where || "inside an organisation"}, and ${name} runs ${placeOf(name) ? (placeOf(name) === "across" ? "across tenants" : "outside any organisation") : "inside one"}, so it is not called in the same call`, `after 0.ms ${name}(...)`);
    };
    eachStmt(effect.body, (stmt) => {
      if (stmt.k === "call") called(stmt.name, stmt.span);
      if (stmt.k !== "after") return;
      // A message runs in the organisation of the call that sent it, or of the one it made; one sent across them names
      // the one it runs in, which only the operator, the clock, and a gate choose.
      if (stmt.in) {
        if (effect.place !== "across") err(stmt.in.span, `effect ${effect.name} runs ${where || "inside an organisation"}, and its messages run ${effect.place === "outside" ? "in the organisation it makes" : "in its own"}, so a message names no other`, `after 0.ms ${stmt.name}(...)`);
        else if (stmt.exec || (prog.effects.has(stmt.name) && placeOf(stmt.name))) err(stmt.in.span, `${stmt.name} runs in no one organisation, so the message names none`, `after 0.ms ${stmt.name}(...)`);
        return;
      }
      if (stmt.exec || effect.place !== "across") return;
      for (const target of [stmt.name, stmt.then?.name, stmt.compensate?.name]) {
        if (target && prog.effects.has(target) && !placeOf(target)) err(stmt.span, `effect ${effect.name} works across organisations, and ${target} runs inside one, which the message does not name`, `after 0.ms ${stmt.name}(...) in id`);
      }
    });
    walkStmts(effect.body, (e) => {
      if (e.k === "call") called(e.name, e.span);
    });
    if (effect.place) {
      walkStmts(effect.body, (e) => {
        if (e.k === "name" && e.n === "tenant") err(e.span, `effect ${effect.name} runs ${where}, and in no one organisation, so it has no tenant`);
      });
    }
  }
  // What the clock and a gate run is in no organisation.
  const notInside = (name: string, span: Span, who: string) => {
    const effect = prog.effects.get(name);
    if (effect && !effect.place) err(span, `${who} runs ${name} in no organisation, and it runs inside one`, `effect ${name}(...) across tenants, or outside tenant`);
  };
  for (const every of prog.everies) notInside(every.name, every.span, "the clock");
  for (const gate of prog.gates) for (const call of gate.calls) notInside(call.name, gate.span, `the gate ${gate.name}`);
  // A pure is given its rows and makes none; a test makes them by calling effects, each in an organisation.
  for (const pure of prog.pures.values()) {
    walkExpr(pure.body, (e) => {
      if (e.k === "record" && rowRecord(e.name)) err(e.span, `pure ${pure.name} makes a row of ${e.name}, which an effect of an organisation makes`, "make it in the effect, which fills its organisation");
    });
  }
  // A test says which organisation each call of an effect of one runs in.
  for (const test of prog.tests) {
    const needsPlace = (name: string, given: SExpr | undefined, span: Span) => {
      const effect = prog.effects.get(name);
      if (effect && !effect.place && effect.name !== "forget" && !given) err(span, `${name} runs inside an organisation, so the test says which`, `${name}(...) as anna in acme`);
    };
    eachStmt(test.body, (stmt) => {
      if (stmt.k === "call") needsPlace(stmt.name, stmt.in, stmt.span);
    });
    walkStmts(test.body, (e) => {
      if (e.k === "call") needsPlace(e.name, e.in, e.span);
    });
  }
  for (const migrate of prog.migrates) {
    if (rowRecord(migrate.record)) err(migrate.span, `a migration of ${migrate.record} in a program with a tenant is not built yet`, "see docs/limits.md");
  }
  if (errors.length) throw errors.length === 1 ? errors[0]! : new CompileErrors(errors);
}

function lower(name: string): string {
  return name.charAt(0).toLowerCase() + name.slice(1);
}

// Where a window is, checked once a screen's components are in place: a screen of an organisation opens in the one
// the window is in, or the one its `go` names from a screen outside any; the home screen, where a window opens at
// `/`, is outside any; and a screen outside any has no `tenant`. A program without a tenant has no places.
export function checkTenantScreens(prog: Program) {
  const errors: CompileError[] = [];
  const err = (span: Span, reason: string, help?: string) => errors.push(new CompileError(reason, span, help));
  if (!prog.tenant) {
    for (const effect of prog.effects.values()) {
      if (effect.place) err(effect.span, `effect ${effect.name} says where it runs among organisations, and the program keeps none apart`, "tenant Company members Member");
    }
    for (const screen of prog.screens.values()) {
      if (screen.outside) err(screen.span, `screen ${screen.name} says outside tenant, and the program keeps no organisations apart`, "tenant Company members Member");
    }
  } else {
    const home = prog.screens.values().next().value;
    if (home && !home.outside) err(home.span, `screen ${home.name} is the home screen, where a window opens at /, in no organisation, so it says so`, "outside tenant");
    for (const screen of prog.screens.values()) {
      eachUi(screen.ui, (node) => {
        for (const action of uiActions(node)) {
          if (action.k !== "go") continue;
          const target = prog.screens.get(action.name);
          if (!target) continue;
          if (action.in && target.outside) err(action.in.span, `screen ${target.name} is outside any organisation, and go names one`, `go ${target.name}(...)`);
          if (!action.in && !target.outside && screen.outside) err(action.span, `screen ${target.name} is of an organisation, and screen ${screen.name} is outside any, so go says which`, `go ${target.name}(...) in id`);
        }
        // A window outside any organisation calls no effect of one, which would run in none.
        if (!screen.outside) return;
        for (const action of uiActions(node)) {
          const effect = action.k === "call" ? prog.effects.get(action.name) : undefined;
          if (effect && !effect.place && effect.name !== "forget") err(action.span, `screen ${screen.name} is outside any organisation, and ${effect.name} runs inside one`, `call it from a screen of the organisation, or say effect ${effect.name}(...) outside tenant`);
        }
      });
      if (!screen.outside) continue;
      const tenantRead = (e: SExpr) => {
        if (e.k === "name" && e.n === "tenant") err(e.span, `screen ${screen.name} is outside any organisation, so it has no tenant`);
      };
      walkUi(screen.ui, tenantRead);
      walkStmts([...screen.locals, ...screen.presence, ...(screen.own ?? [])], tenantRead);
      if (screen.allow) walkExpr(screen.allow, tenantRead);
    }
    // A window is told to a screen of an organisation in the one it is in, by an effect inside it; an effect outside
    // any, or across them, says which, as the one it made. A screen outside any is in none.
    for (const effect of prog.effects.values()) {
      eachStmt(effect.body, (stmt) => {
        if (stmt.k !== "tell" || stmt.op !== "go") return;
        const target = prog.screens.get(stmt.arg);
        if (!target) return;
        if (stmt.in && target.outside) err(stmt.in.span, `screen ${target.name} is outside any organisation, and go names one`, `tell go ${target.name}(...)`);
        if (!stmt.in && !target.outside && effect.place) err(stmt.span, `effect ${effect.name} runs ${effect.place === "across" ? "across tenants" : "outside any organisation"}, and screen ${target.name} is of one, so the go says which`, `tell go ${target.name}(...) in id`);
      });
    }
  }
  if (errors.length) throw errors.length === 1 ? errors[0]! : new CompileErrors(errors);
}
