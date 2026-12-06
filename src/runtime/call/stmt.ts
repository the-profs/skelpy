import type { Env, FoldStat } from "../../eval/eval.ts";
import type { SExpr } from "../../syntax/expr.ts";
import { crossingText, type Event } from "../../log/log.ts";
import type { Item, Stmt } from "../../syntax/parser.ts";
import type { SessionState } from "../session/presence.ts";
import type { Program } from "../../check/program.ts";
import { carryRows, hasTwins, rowAt, sameRow } from "../../value/rows.ts";
import { equal, field, isTruthy, rec, reveal, setField, vint, vtext, NONE, type Value } from "../../value/value.ts";
import type { Outcome } from "./outcome.ts";
import { childExprs } from "../../check/walk.ts";

// An effect that stops with an outcome. `detail` says why in the server log, for what the caller is not told.
export class Halt extends Error {
  constructor(readonly failure: string, readonly detail?: string) {
    super(failure);
  }
}

export class Reject extends Error {
  constructor(readonly text: string) {
    super(text);
  }
}

export type StmtHost = {
  readonly seq: bigint;
  readonly time: bigint;
  readonly worldId: string;
  readonly gateKeyTtl: number;
  readonly clockId: Value;
  readonly prog: Program;
  evBound(expr: SExpr, env: Env): { value: Value; binds: [string, Value][] };
  readonly shared: Map<string, Value>;
  readonly sessions: Map<string, SessionState>;
  readonly forcedFull: Set<string>;
  readonly foldStats: Map<string, FoldStat>;
  readonly turnForgets: Value[];
  readonly turnSchedule: Value[];
  readonly gateSeen: Map<string, bigint>;
  readonly gateKeys: Set<string>;
  readonly gateIds: Map<string, Value>;
  readonly tells: { op: string; arg: string; args: Value[]; who?: string }[];
  readonly log: Event[];
  readonly presentCount: number;
  pendingFold: FoldStat | null;
  effectResult: Value;
  lastOutcome: Outcome;
  forcedCaller: Value | undefined;
  forcedAs: string | undefined;
  turnGateKey: string;
  screenArgs: Value[];
  session(name: string, id?: Value): Value;
  close(name: string): void;
  ev(expr: SExpr, env: Env): Value;
  // What a `let x = effect(...)` binds: the result, or none for a call that failed.
  invoke(stmt: { name: string; args: SExpr[]; as?: string }, env: Env, session: string): Value;
  setLocal(session: string, name: string, value: Value): void;
  advance(ms: number): void;
  go(session: string, screen: string, args: Value[]): boolean;
  back(session: string): boolean;
  scrollWord(session: string, word: string): void;
  bindRuntime(env: Env): void;
  hashArgs(args: Value[]): string;
  screenAllowed(session: string, screen: Item & { k: "screen" }, args: Value[]): boolean;
  visibleShared(): Env;
  noteWrite(name: string, value: Value): void;
};

export function runStmts(host: StmtHost, body: Stmt[], env: Env, writes: [string, Value][], session: string) {
  for (const stmt of body) {
    if (stmt.k === "allow") continue;
    if (stmt.k === "session") {
      host.session(stmt.name);
      env.set(stmt.name, host.sessions.get(stmt.name)!.id);
      continue;
    }
    if (stmt.k === "close") {
      host.close(stmt.name);
      continue;
    }
    if (stmt.k === "let") {
      host.pendingFold = null;
      // The checker has allowed an effect here only as the whole of the line; anything else is a value.
      const value = stmt.expr.k === "call" && host.prog.effects.has(stmt.expr.name) ? host.invoke(stmt.expr, env, session) : host.ev(stmt.expr, env);
      env.set(stmt.name, value);
      if (host.pendingFold) host.foldStats.set(stmt.name, host.pendingFold);
      continue;
    }
    if (stmt.k === "queueFull") {
      host.forcedFull.add(stmt.name);
      try {
        runStmts(host, stmt.body, env, writes, session);
      } finally {
        host.forcedFull.delete(stmt.name);
      }
      continue;
    }
    if (stmt.k === "assign") {
      const value = host.ev(stmt.expr, env);
      // `=` changes what the window of the caller keeps. Shared state is written with `<-`, and the checker sees to it.
      if (session !== "test") host.setLocal(session, stmt.name, value);
      env.set(stmt.name, value);
      continue;
    }
    if (stmt.k === "forget") {
      host.turnForgets.push(host.ev(stmt.subject, env));
      continue;
    }
    if (stmt.k === "write") {
      const value = reveal(host.ev(stmt.expr, env));
      const index = stmt.path.steps.find((step) => step.k === "index");
      const named = stmt.path.steps.find((step) => step.k === "field");
      if (index?.k === "index" && named?.k === "field") {
        const key = host.ev(index.i, env);
        const cur = env.get(stmt.path.root);
        const prev = cur?.t === "list" ? cur.xs : [];
        const xs = prev.slice();
        const at = rowAt(prev, key, true);
        // A field is written on a row that is there. A row is made whole, with `rows[id] <- Record { ... }`.
        if (at < 0) throw new Halt("unavailable", `${stmt.path.root} has no row at that key, so its ${named.name} is not written`);
        const row = xs[at]!;
        const nextRow = keepType(row, setField(row, named.name, value));
        const place = at >= 0 ? at : xs.length;
        xs[place] = nextRow;
        carryRows(prev, xs, place, place + 1);
        const next: Value = { t: "list", xs };
        writes.push([stmt.path.root, next]);
        host.noteWrite(stmt.path.root, next);
        env.set(stmt.path.root, next);
        continue;
      }
      if (index?.k === "index" && stmt.path.steps.length === 1) {
        const key = host.ev(index.i, env);
        // A row is found by its id, so the row written at a key has that key. Anything else is a row that no key finds.
        const own = value.t === "rec" ? field(value, "id") : undefined;
        if (own && !sameRow(value, key)) throw new Halt("unavailable");
        const cur = env.get(stmt.path.root);
        const prev = cur?.t === "list" ? cur.xs : [];
        const xs = prev.slice();
        const at = rowAt(prev, key, true);
        const place = at >= 0 ? at : xs.length;
        xs[place] = value;
        carryRows(prev, xs, place, place + 1);
        const next: Value = { t: "list", xs };
        writes.push([stmt.path.root, next]);
        host.noteWrite(stmt.path.root, next);
        env.set(stmt.path.root, next);
        continue;
      }
      if (stmt.path.steps.length === 0) {
        writes.push([stmt.path.root, value]);
        host.noteWrite(stmt.path.root, value);
        env.set(stmt.path.root, value);
        continue;
      }
      if (named?.k === "field" && stmt.path.steps.length === 1) {
        // A field of a record that is a shared name of its own.
        const cur = env.get(stmt.path.root);
        if (cur?.t !== "rec") throw new Halt("unavailable");
        const next = keepType(cur, setField(cur, named.name, value));
        writes.push([stmt.path.root, next]);
        host.noteWrite(stmt.path.root, next);
        env.set(stmt.path.root, next);
        continue;
      }
      // The checker refuses every other shape, so a line that comes here is a mistake in Skelpy and not to be skipped.
      throw new Error(`cannot write ${stmt.path.root}${stmt.path.steps.map((step) => (step.k === "field" ? `.${step.name}` : "[...]")).join("")}`);
    }
    if (stmt.k === "reject") {
      const said = host.ev(stmt.text, env);
      throw new Reject(said.t === "text" ? said.s : "");
    }
    if (stmt.k === "call") {
      host.invoke(stmt, env, session);
      continue;
    }
    if (stmt.k === "result") {
      host.effectResult = host.ev(stmt.expr, env);
      continue;
    }
    if (stmt.k === "after") {
      const at = host.time + BigInt(stmt.ms);
      let args = stmt.args.map((arg) => host.ev(arg, env));
      let name = stmt.name;
      let hashed = args;
      let target: { db: string; sql: Value } | null = null;
      if (stmt.exec) {
        // A write to a database goes by the connection's own name, and its statement is part of what the key holds:
        // the same key with another statement is another intention, and is refused as one.
        const conn = env.get(stmt.exec.conn);
        if (conn?.t !== "tag" || !conn.name.startsWith("secret:")) throw new Halt("unavailable", `${stmt.exec.conn} is not a connection`);
        const sql = args[0];
        if (sql?.t !== "text") throw new Halt("unavailable", "a write names its statement");
        target = { db: conn.name.slice("secret:".length), sql };
        name = `${target.db}.exec`;
        args = args.slice(1);
        hashed = [sql, ...args];
      }
      const op: Record<string, Value> = { op: vtext("after"), name: vtext(name), args: { t: "list", xs: args }, at: vint(at) };
      if (target) {
        op.db = vtext(target.db);
        op.sql = target.sql;
      }
      if (stmt.key) {
        const key = crossingText(host.ev(stmt.key, env));
        if (!key || !stmt.compensate) throw new Halt("unavailable");
        // The key is scoped to the effect it calls, so one value may name two intentions.
        op.key = vtext(`${name}|${key}`);
        op.hash = vtext(host.hashArgs(hashed));
        if (stmt.then) {
          op.then = vtext(stmt.then.name);
          op.thenArgs = { t: "list", xs: stmt.then.args.map((arg) => host.ev(arg, env)) };
        }
        op.from = vtext(host.worldId);
        op.undo = vtext(stmt.compensate.name);
        op.undoArgs = { t: "list", xs: stmt.compensate.args.map((arg) => host.ev(arg, env)) };
      }
      host.turnSchedule.push(rec(op));
      continue;
    }
    if (stmt.k === "stop") {
      const args = stmt.args.map((arg) => host.ev(arg, env));
      host.turnSchedule.push(rec({ op: vtext("stop"), name: vtext(stmt.name), args: { t: "list", xs: args } }));
      continue;
    }
    if (stmt.k === "drop") {
      const index = stmt.path.steps.find((step) => step.k === "index");
      if (index?.k === "index") {
        const key = host.ev(index.i, env);
        const cur = env.get(stmt.path.root);
        const prev = cur?.t === "list" ? cur.xs : [];
        const at = rowAt(prev, key, true);
        const twin = at >= 0 && hasTwins(prev);
        const xs = at < 0 ? prev : twin ? prev.filter((item) => !sameRow(item, key)) : prev.slice(0, at).concat(prev.slice(at + 1));
        if (at >= 0 && !twin) carryRows(prev, xs, at, at);
        const next: Value = { t: "list", xs };
        writes.push([stmt.path.root, next]);
        host.noteWrite(stmt.path.root, next);
        env.set(stmt.path.root, next);
      }
      continue;
    }
    if (stmt.k === "at") {
      host.advance(stmt.ms);
      runStmts(host, stmt.body, env, writes, session);
      continue;
    }
    if (stmt.k === "gateCall") {
      const token = `${stmt.name}\0${stmt.key}`;
      const seenAt = host.gateSeen.get(token);
      if (seenAt !== undefined && host.gateKeyTtl > 0 && host.time - seenAt > BigInt(host.gateKeyTtl)) {
        host.lastOutcome = { ok: false, failure: "unavailable" };
        continue;
      }
      if (!host.gateKeys.has(token)) {
        const before = host.seq;
        const caller = host.gateIds.get(stmt.name) ?? host.clockId;
        const prevCaller = host.forcedCaller;
        const prevAs = host.forcedAs;
        const prevKey = host.turnGateKey;
        host.forcedCaller = caller;
        host.forcedAs = stmt.name;
        host.turnGateKey = token;
        host.session(stmt.name, caller);
        runStmts(host, stmt.body, env, writes, stmt.name);
        host.forcedCaller = prevCaller;
        host.forcedAs = prevAs;
        host.turnGateKey = prevKey;
        if (host.seq > before) {
          host.gateKeys.add(token);
          host.gateSeen.set(token, host.time);
        }
      }
      continue;
    }
    if (stmt.k === "expect") {
      let held: Value;
      try {
        held = evalTest(host, stmt.expr, env);
      } catch (err) {
        // A field of a row that is not there fails the line, and the line says which row.
        const missing = missingRow(host, stmt.expr, env);
        if (missing) throw new Error(`expected ${showExpr(stmt.expr)}, and ${showExpr(missing)} is not there`);
        throw err;
      }
      if (!isTruthy(held)) throw new Error(`expected ${showExpr(stmt.expr)} at seq ${host.seq}`);
      continue;
    }
    if (stmt.k === "expectFailure") {
      if (!(host.lastOutcome.ok === false && host.lastOutcome.failure === stmt.name)) {
        throw new Error(`expected failure ${stmt.name}`);
      }
      host.lastOutcome = { ok: true, result: NONE };
      continue;
    }
    if (stmt.k === "expectReject") {
      if (!(host.lastOutcome.ok === false && host.lastOutcome.reject === stmt.text)) {
        throw new Error(`expected reject ${stmt.text}`);
      }
      host.lastOutcome = { ok: true, result: NONE };
      continue;
    }
    if (stmt.k === "tell") {
      const told = stmt.args.map((arg) => host.ev(arg, env));
      const who = session === "test" ? ([...host.sessions.keys()].at(-1) ?? "test") : session;
      // What a window is told happens when the effect commits, and not at all when it does not (world.ts).
      if (stmt.op === "go") {
        const screen = host.prog.screens.get(stmt.arg);
        if (!screen || !host.screenAllowed(who, screen, told)) continue;
      }
      host.tells.push({ op: stmt.op, arg: stmt.arg, args: told, who });
      continue;
    }
    if (stmt.k === "if") {
      const cond = host.evBound(stmt.cond, env);
      if (!isTruthy(cond.value)) {
        runStmts(host, stmt.else, env, writes, session);
        continue;
      }
      // The names the condition binds are there for the block, and what they shadowed is put back after.
      const shadowed = cond.binds.map(([name]) => [name, env.get(name)] as const);
      for (const [name, value] of cond.binds) env.set(name, value);
      try {
        runStmts(host, stmt.then, env, writes, session);
      } finally {
        for (const [name, before] of shadowed) {
          if (before) env.set(name, before);
          else env.delete(name);
        }
      }
    }
  }
}

function evalTest(host: StmtHost, expr: SExpr, env: Env): Value {
  const wrapped = new Map(env);
  host.bindRuntime(wrapped);
  wrapped.set("history", historyValue(host.log));
  wrapped.set("presence", rec({ count: vint(host.presentCount) }));
  for (const [name, state] of host.sessions) wrapped.set(name, state.id);
  for (const effect of host.prog.effects.keys()) {
    if (!wrapped.has(effect)) wrapped.set(effect, vtext(effect));
  }
  for (const [name, value] of host.visibleShared()) wrapped.set(name, value);
  return host.ev(expr, wrapped);
}

function historyValue(log: Event[]): Value {
  const last = log.at(-1);
  return rec({
    empty: { t: "bool", v: log.length === 0 },
    last: last ? rec({ name: vtext(last.name), who: last.caller }) : rec({ name: vtext(""), who: NONE }),
    names: { t: "list", xs: log.map((event) => vtext(event.name)) },
  });
}

function keepType(row: Value, next: Value): Value {
  if (row.t === "rec" && next.t === "rec") return { ...next, type: row.type, ver: row.ver };
  return next;
}

// The first row that an expectation reads a field of and that is not there.
function missingRow(host: StmtHost, expr: SExpr, env: Env): SExpr | null {
  const look = (e: SExpr): SExpr | null => {
    if (e.k === "field" && e.a.k === "index") {
      try {
        if (evalTest(host, e.a, env).t === "none") return e.a;
      } catch {
        return null;
      }
    }
    for (const child of childExprs(e)) {
      const found = look(child);
      if (found) return found;
    }
    return null;
  };
  return look(expr);
}

function showExpr(expr: SExpr): string {
  switch (expr.k) {
    case "name":
      return expr.n;
    case "int":
      return String(expr.n);
    case "text":
      return JSON.stringify(expr.s);
    case "bool":
      return String(expr.v);
    case "money":
      return `${expr.cents} ${expr.cur}`;
    case "unop":
      return `${expr.op === "not" ? "not " : "-"}${showExpr(expr.a)}`;
    case "binop":
      return `${showExpr(expr.a)} ${expr.op} ${showExpr(expr.b)}`;
    case "field":
      return `${showExpr(expr.a)}.${expr.name}`;
    case "index":
      return `${showExpr(expr.a)}[${showExpr(expr.i)}]`;
    case "call":
    case "preview":
      return `${expr.k === "preview" ? "preview " : ""}${expr.name}(${expr.args.map(showExpr).join(", ")})`;
    case "method":
      return `${showExpr(expr.recv)}.${expr.name}(${expr.args.map(showExpr).join(", ")})`;
    case "is":
      return `${showExpr(expr.a)} is ${expr.pattern.k === "some" ? (expr.pattern.name ? `some(${expr.pattern.name})` : "some") : expr.pattern.k === "tag" ? expr.pattern.name : "none"}`;
    case "forgotten":
      return `forgotten ${showExpr(expr.subject)}`;
    default:
      return expr.k;
  }
}
