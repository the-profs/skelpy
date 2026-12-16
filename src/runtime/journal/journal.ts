import { Outbox } from "../../log/outbox.ts";
import { nextAt } from "../calendar.ts";
import { createHash, randomBytes } from "crypto";
import type { Program } from "../../check/program.ts";
import { schemaProblems, type SchemaHeader } from "../../check/schema.ts";
import { lostByProgram } from "./kept.ts";
import { encode } from "../../value/codec.ts";
import { evalExpr } from "../../eval/eval.ts";
import type { SExpr } from "../../syntax/expr.ts";
import {
  CROSS,
  carriedKey,
  eventFrom,
  eventValue,
  RowFold,
  foldCrossings,
  frame,
  accountFrame,
  frameKind,
  saltOf,
  hasMagic,
  isRowPatch,
  legacyFrames,
  LOG_FORMAT,
  LOG_MAGIC,
  readHeader,
  replayPending,
  scanFrames,
  textOf,
  u32bytes,
  type Crossing,
  type Event,
  type PendingJob,
} from "../../log/log.ts";
import { renameCrossKey, renameEvent, renameGateKey, renameHeader, renameValue } from "../../log/rename.ts";
import { lockPersonal, unlockPersonal, type KeyStore } from "../../log/keys.ts";
import type { CheckpointData } from "./checkpoint.ts";
import { tokenKey } from "../call/admit.ts";
import { redactValue } from "../../value/personal.ts";
import { carryRows, rowsWritten } from "../../value/rows.ts";
import { field, hexOf, idKey, mapContainers, rec, reveal, vint, vtext, NONE, type Value } from "../../value/value.ts";

// When a job of `every` is next due after a time: a period later, or the next time of day in its zone.
export function nextEvery(job: EveryJob, after: bigint): bigint {
  return job.daily ? BigInt(nextAt(Number(after), job.daily.minute, 1, job.daily.zone)) : after + BigInt(job.ms);
}

export type EveryJob = { name: string; args: SExpr[]; ms: number; at: bigint; daily?: { minute: number; zone: string; key: string } };

// What an event of the clock says when it is a run of a job at a time of day: which job, by its key.
export function everyMark(key: string): Value {
  return rec({ op: vtext("every"), job: vtext(key) });
}

// When a job at a time of day last ran, committed or refused. A log written before runs were marked has no mark, and
// there the last event of the clock with the job's effect is taken.
export function lastEveryRun(log: Event[], job: EveryJob, clock: Value): bigint | undefined {
  let unmarked: bigint | undefined;
  for (let i = log.length - 1; i >= 0; i--) {
    const event = log[i]!;
    const ops = event.schedule?.t === "list" ? event.schedule.xs : [];
    if (ops.some((op) => textOf(op, "op") === "every" && textOf(op, "job") === job.daily?.key)) return event.time;
    if (unmarked === undefined && event.name === job.name && idKey(event.caller) === idKey(clock) && !ops.some((op) => textOf(op, "op") === "every")) unmarked = event.time;
  }
  return unmarked;
}

export type Journal = {
  readonly prog: Program;
  readonly header: SchemaHeader;
  log: Event[];
  seq: bigint;
  time: bigint;
  nextId: number;
  newId(): Value;
  readonly accounts: Map<string, Value>;
  readonly gateIds: Map<string, Value>;
  shared: Map<string, Value>;
  // What a test said its state starts from, `stock = 5`, in place of the program's start values.
  readonly starts: ReadonlyMap<string, Value>;
  pending: PendingJob[];
  gateKeys: Set<string>;
  doneCross: Set<string>;
  outbox: Outbox;
  forgetDone: Set<string>;
  readonly everyNext: EveryJob[];
  durable: number;
  // The file starts with the frame that says what the log is, so what comes next can be appended to it.
  headed: boolean;
  rewrite: boolean;
  // The events a forget cleared, which a store that keeps events by number writes again one by one.
  redacted: Event[] | null;
  logCut: { bytes: number; events: number } | null;
  readonly autoDeliver: boolean;
  lastCrossing: Crossing | null;
  crossHash: Map<string, string>;
  // The key of each person, by the hex of their id, kept apart from the log (log/keys.ts): every personal value
  // the log writes is sealed with it, and `forget` deletes it.
  readonly keys: KeyStore;
  // Whether the log that was read was written before personal values were sealed, and is written again sealed.
  unsealed: boolean;
  // The salt of the frames after the root, or null for a log written before there was one.
  salt: Uint8Array | null;
};

export function exportJournal(state: Journal): Uint8Array {
  return encode(sealed(state, logRoot(state, state.log.map(eventValue))));
}

// A value as the log keeps it on disk, each person's value sealed with their key.
function sealed(state: Journal, value: Value): Value {
  return lockPersonal(value, state.keys);
}

// `start` is a checkpoint: the bytes then hold the root and only the frames after it, and what the checkpoint keeps
// stands for the events before it.
export function ingestLog(state: Journal, bytes: Uint8Array, hooks: { reindex(): void; deliver(): void }, start?: CheckpointData): number {
  const framed = hasMagic(bytes);
  const scanned = framed ? scanFrames(bytes) : legacyFrames(bytes);
  const { values: frames, end, lost } = scanned;
  state.logCut = lost > 0 || end < bytes.length ? { bytes: bytes.length - end, events: lost } : null;
  const root = frames[0];
  if (!root) return end;
  const format = field(root, "format");
  if (format?.t === "int" && format.n > BigInt(LOG_FORMAT)) {
    throw new Error(`this log was written by a newer skelpy (log format ${format.n}, and this one reads up to ${LOG_FORMAT}). Open it with that version or a later one.`);
  }
  // What the log holds under a name that a declaration now gives with `was` is read under the new one.
  const renames = state.prog.renames;
  const header = renameHeader(renames, readHeader(root));
  const unread = schemaProblems(state.prog, header);
  if (unread.length) throw new Error(unread.join("\n"));
  state.salt = saltOf(root) ?? null;
  const embedded = field(root, "events");
  const embeddedEvents = embedded?.t === "list" ? embedded.xs : [];
  const rest = frames.slice(1);
  // Each frame after the root is a visitor, a person's key, or an event, told apart once.
  const visitors: Value[] = [];
  const keyFrames: Value[] = [];
  const appended: Value[] = [];
  for (const value of rest) {
    const kind = frameKind(value);
    if (kind === "account") visitors.push(value);
    else if (kind === "key") keyFrames.push(value);
    else appended.push(value);
  }
  // A log of format 3 kept the keys in itself, and its personal values as they are: the keys go to where the keys are
  // kept, and the log is written again without them, sealed.
  const keys = field(root, "keys");
  if (start?.legacyKeys) for (const [subject, key] of start.legacyKeys) state.keys.adopt(subject, key);
  if (keys?.t === "rec") for (const [subject, key] of keys.f) if (key.t === "text") state.keys.adopt(subject, key.s);
  for (const item of keyFrames) state.keys.adopt(textOf(item, "subject"), textOf(item, "key"));
  state.unsealed = !(format?.t === "int" && format.n >= BigInt(LOG_FORMAT));
  state.log = (embeddedEvents.length > 0 ? embeddedEvents : appended).map((value) => renameEvent(renames, eventFrom(unlockPersonal(value, state.keys))));
  const seq = field(root, "seq");
  const time = field(root, "time");
  const next = field(root, "next");
  if (seq?.t === "int") state.seq = seq.n;
  if (time?.t === "int") state.time = time.n;
  if (start && start.seq > state.seq) state.seq = start.seq;
  if (start && start.time > state.time) state.time = start.time;
  // The header says where the log stood when it was last written whole. What was appended since is later.
  for (const event of state.log) {
    if (event.seq > state.seq) state.seq = event.seq;
    if (event.time > state.time) state.time = event.time;
  }
  if (next?.t === "int") state.nextId = Number(next.n);
  if (start && start.nextId > state.nextId) state.nextId = start.nextId;
  state.accounts.clear();
  if (start) for (const [token, id] of start.accounts) state.accounts.set(token, id);
  const accounts = start ? undefined : field(root, "accounts");
  // A log from before tokens were hashed has the tokens themselves, which are 32 characters and not 64.
  let legacy = false;
  if (accounts?.t === "rec") {
    for (const [token, id] of accounts.f) {
      if (token.length === 64) state.accounts.set(token, id);
      else {
        state.accounts.set(tokenKey(token), id);
        legacy = true;
      }
    }
  }
  // The people who came after the log was last written whole, and the identities handed out by then.
  let top = state.nextId;
  for (const visitor of visitors) {
    const token = field(visitor, "token");
    const id = field(visitor, "id");
    const after = field(visitor, "next");
    if (token?.t === "text" && id) state.accounts.set(token.s, id);
    if (after?.t === "int") top = Math.max(top, Number(after.n));
  }
  for (const event of state.log) top = Math.max(top, event.next);
  state.nextId = top;
  if (legacy) state.rewrite = true;
  const gates = field(root, "gates");
  const given = new Set<string>();
  // A gate that was renamed keeps its identity, which a person's `allow` and the gate's answered messages hold.
  const gateName = (name: string) => renames.get(name) ?? name;
  if (start) {
    for (const [name, id] of start.gateIds) {
      state.gateIds.set(gateName(name), id);
      given.add(gateName(name));
    }
  } else if (gates?.t === "rec") {
    for (const [name, id] of gates.f) {
      state.gateIds.set(gateName(name), id);
      given.add(gateName(name));
    }
  }
  // Compaction wrote a snapshot in place of the events before it. No command ever reached it, and rule 4 keeps
  // the history, so a log that holds one is not read as if the events were all there.
  const snapshot = field(root, "snapshot");
  if (snapshot && snapshot.t !== "none") throw new Error("this log was compacted, and this version of skelpy reads only a log that has every event");
  state.shared = foldShared(state, null, start ? checkpointShared(state.prog, start) : undefined);
  // A log from before the next identity was kept with each commit does not say what was handed out since it
  // was last written whole, so it is read for the largest one.
  if (!start && state.log.some((event) => event.next < 0)) state.nextId = Math.max(state.nextId, idFloor(state));
  // A gate that the log does not know is new to this program, and has the identity of a gate of its name.
  for (const gate of state.prog.gates) {
    if (given.has(gate.name)) continue;
    state.gateIds.set(gate.name, gateId(gate.name));
    state.rewrite = true;
  }
  const rename = (name: string) => renames.get(name) ?? name;
  state.pending = replayPending(state.log, start ? start.pending.map((job) => ({ ...job, name: rename(job.name), args: job.args.map((arg) => renameValue(renames, arg)) })) : []);
  state.gateKeys = new Set([...(start?.gateKeys ?? []).map((key) => renameGateKey(renames, key)), ...state.log.map((event) => event.gateKey).filter((key) => key.length > 0)]);
  state.doneCross = new Set([...state.gateKeys].filter((key) => key.startsWith(CROSS)).map(carriedKey));
  state.crossHash = new Map([...(start?.crossHash ?? [])].map(([key, hash]) => [renameCrossKey(renames, key), hash]));
  const outbox = (start?.outbox ?? []).map((job) => ({
    ...job,
    name: job.exec ? `${rename(job.exec.db)}.exec` : rename(job.name),
    // A message is known by the effect it calls, which may have been renamed. A write keeps its key, which the
    // database holds; its connection may have been renamed.
    key: renameCrossKey(renames, job.key),
    elseName: rename(job.elseName),
    thenName: rename(job.thenName),
    args: job.args.map((arg) => renameValue(renames, arg)),
    elseArgs: job.elseArgs.map((arg) => renameValue(renames, arg)),
    thenArgs: job.thenArgs.map((arg) => renameValue(renames, arg)),
    ...(job.exec ? { exec: { ...job.exec, db: rename(job.exec.db) } } : {}),
  }));
  state.outbox = foldCrossings(state.log, outbox, state.doneCross, state.crossHash);
  // What the log holds that the program would lose is refused before anything runs.
  const gone = lostByProgram(state.prog, state);
  if (gone.length) throw new Error(gone.join("\n"));
  const forgotten = field(root, "forgotten");
  for (const item of start?.forgetDone ?? []) state.forgetDone.add(item);
  if (forgotten?.t === "list") {
    for (const item of forgotten.xs) if (item.t === "text") state.forgetDone.add(item.s);
  }
  // A forget that the log holds and whose keys were not deleted, as when the process stopped between the two, deletes
  // them now; one the log does not hold was never answered, and its people keep their keys.
  const planned = state.keys.planned();
  state.keys.drop(planned.filter((item) => item.seq <= state.seq).map((item) => item.subject));
  state.keys.cancel(planned.filter((item) => item.seq > state.seq).map((item) => item.subject));
  hooks.reindex();
  if (state.autoDeliver) hooks.deliver();
  for (const job of state.everyNext) {
    const last = [...state.log].reverse().find((event) => event.name === job.name)?.time ?? lastOf(start, renames, `effect:${job.name}`);
    job.at = nextEvery(job, last ?? state.time);
  }
  const oneFrame = embeddedEvents.length > 0 && frames.length === 1;
  state.durable = framed && !oneFrame ? state.log.length : 0;
  state.headed = framed && !oneFrame;
  return end;
}

// One more than the largest identity that was counted out, found in what the log holds. An identity that came from
// outside, as a hex word given to `skelpy call`, is not one that was counted out.
function idFloor(state: Journal): number {
  let top = -1;
  const look = (value: Value) => {
    if (value.t === "id") {
      if (value.b.subarray(0, 12).every((byte) => byte === 0)) top = Math.max(top, new DataView(value.b.buffer, value.b.byteOffset).getUint32(12, true));
      return;
    }
    mapContainers(value, (child) => (look(child), child));
  };
  for (const value of state.shared.values()) look(value);
  for (const event of state.log) for (const part of [event.caller, event.args, event.result, event.writes]) look(part);
  for (const id of state.accounts.values()) look(id);
  return top + 1;
}

// A person who comes after the log was written whole is one frame at its end.
export function persistAccount(
  state: Journal,
  key: string,
  id: Value,
  io: { append: ((bytes: Uint8Array) => void) | null; store: ((bytes: Uint8Array) => void) | null },
) {
  if (io.append && state.headed && !state.rewrite) {
    io.append(accountFrame(key, id, state.nextId, state.salt));
    return;
  }
  // The file is not there yet, or is not one that can be appended to. It is written whole, which is little when no
  // commit has been made, and is how a log from before this is brought up to date.
  if (!io.store) return;
  storeWhole(state, io.store);
  state.rewrite = false;
  state.durable = state.log.length;
  state.headed = true;
}

// Where the marks of a person are, as the index of marks knows them: `log:<seq>` is an event,
// `name:<collection>` is the state, and `msg:<key>` is a message not yet delivered. `drop` takes the
// person out of the index once they are cleared.
// `base` gives an event before a checkpoint that is not in memory, so a forget clears it where it is kept.
export type ForgetHooks = { where(id: Value): string[]; drop(id: Value): void; reindex(): void; base?(seq: bigint): Event | undefined };

export function revertForgets(state: Journal, ids: Value[], hooks: ForgetHooks): () => void {
  const log = state.log;
  const shared = new Map(state.shared);
  const outbox = state.outbox;
  const pending = state.pending;
  const lastCrossing = state.lastCrossing;
  const forgetDone = new Set(state.forgetDone);
  // The events that hold a mark are copied before they are cleared, and every other event is the
  // same object as before.
  state.log = log.slice();
  const copied = new Set<Event>();
  const outside = new Map<bigint, Event>();
  for (const id of ids) redactId(state, id, hooks, copied, outside);
  state.redacted = [...copied, ...outside.values()];
  // The keys of the people go once the commit is on disk (World), and not before: a commit that fails keeps them.
  return () => {
    state.log = log;
    state.shared = shared;
    state.outbox = outbox;
    state.pending = pending;
    state.lastCrossing = lastCrossing;
    state.forgetDone = forgetDone;
    state.redacted = null;
    hooks.reindex();
  };
}

// What a forget changes in a store that keeps events by number: the events it cleared, and the root.
export type RowChange = { events: { seq: number; frame: Uint8Array }[]; root: Uint8Array };

export function persistJournal(
  state: Journal,
  event: Event | undefined,
  io: {
    append: ((bytes: Uint8Array, seq?: number) => void) | null;
    store: ((bytes: Uint8Array) => void) | null;
    count: ((events: number) => void) | null;
    rows?: ((change: RowChange) => void) | null;
  },
) {
  let rewrite = state.rewrite;
  state.rewrite = false;
  // A forget in a store that keeps events by number: the events it cleared are written again where they are, with
  // the root, and the rest of the log is not touched.
  if (rewrite && state.redacted && io.rows && state.headed && event && state.durable === state.log.length - 1) {
    io.rows({
      events: state.redacted.map((item) => ({ seq: Number(item.seq), frame: frame(encode(sealed(state, eventValue(item))), state.salt) })),
      root: frame(encode(logRoot(state, []))),
    });
    state.redacted = null;
    rewrite = false;
  }
  state.redacted = null;
  if (!rewrite && event && io.append && state.headed && state.durable === state.log.length - 1) {
    io.append(frame(encode(sealed(state, eventValue(event))), state.salt), Number(event.seq));
    state.durable = state.log.length;
    io.count?.(state.log.length);
    return;
  }
  if (io.store) storeWhole(state, io.store);
  state.durable = state.log.length;
  if (io.store) state.headed = true;
}

// `from` is the state at a checkpoint, which the events of the log come after.
export function foldShared(state: Journal, until: bigint | null, from?: Map<string, Value>): Map<string, Value> {
  const shared = new Map<string, Value>();
  const folds = new Map<string, RowFold>();
  for (const item of state.prog.shared.values()) shared.set(item.name, state.starts.get(item.name) ?? evalExpr(item.init, new Map()));
  // A name the program gave up with `retired` is read by nothing: its history stays in the log.
  const retired = state.prog.retired;
  for (const [name, value] of from ?? []) if (!retired.has(name)) shared.set(name, value);
  for (const event of state.log) {
    if (until !== null && event.time > until) break;
    if (event.writes.t !== "rec") continue;
    for (const [name, value] of event.writes.f) if (!retired.has(name)) applyLogged(shared, folds, name, value, state.prog, event.schema);
  }
  for (const [name, fold] of folds) shared.set(name, fold.finish());
  return shared;
}

export function patchesAfter(state: Journal, seq: bigint): Record<string, Value> {
  const changed: Record<string, Value> = {};
  for (const event of state.log) {
    if (event.seq <= seq || event.writes.t !== "rec") continue;
    for (const [name, value] of event.writes.f) {
      if (isRowPatch(value)) changed[name] = value;
      else changed[name] = migrateValue(state.prog, committedValue(value), event.schema);
    }
  }
  return changed;
}

// The place of an event in a log that is in order of seq.
function eventAt(log: readonly Event[], seq: bigint): number {
  let low = 0;
  let high = log.length - 1;
  while (low <= high) {
    const mid = (low + high) >> 1;
    const found = log[mid]!.seq;
    if (found === seq) return mid;
    if (found < seq) low = mid + 1;
    else high = mid - 1;
  }
  return log.findIndex((event) => event.seq === seq);
}

// Clears the rows of a collection that the places name, and no other row. A row id may hold a colon
// itself, so each stretch of a place that ends at a colon is tried as the id. Any row that is hit and
// is not the right one is cleared of the same person and no more, so a hit too many does no harm. When a
// place names no row, or the list cannot say which row a place is, the whole list is cleared.
function redactRows(value: Value, places: string[], walk: (value: Value) => Value): Value {
  if (value.t !== "list") return walk(value);
  const at = new Set<number>();
  for (const place of places) {
    const parts = place.split(":");
    let found = false;
    for (let n = 1; n <= parts.length; n++) {
      const hits = rowsWritten(value.xs, parts.slice(0, n).join(":"));
      if (hits === null) return walk(value);
      for (const hit of hits) {
        at.add(hit);
        found = true;
      }
    }
    if (!found) return walk(value);
  }
  const xs = value.xs.slice();
  for (const hit of at) xs[hit] = walk(xs[hit]!);
  carryRows(value.xs, xs, Math.min(...at), Math.max(...at) + 1);
  return { t: "list", xs };
}

// Clears one person where the index says their marks are, and only there: the events that name
// them, the collections that hold them, and the messages that carry them. A snapshot is not in the
// index, so it is read whole.
function redactId(state: Journal, id: Value, hooks: ForgetHooks, copied: Set<Event>, outside: Map<bigint, Event>) {
  const walk = (value: Value) => redactValue(value, id);
  const places = hooks.where(id);
  const named = (prefix: string) => places.filter((place) => place.startsWith(prefix)).map((place) => place.slice(prefix.length));
  // A collection inside a value adds `:<id>` to a place, so the seq is what stands before the first colon.
  for (const seq of new Set(named("log:").map((place) => place.split(":")[0]!))) {
    const at = eventAt(state.log, BigInt(seq));
    let event: Event;
    if (at < 0) {
      // An event before a checkpoint, read from where it is kept, cleared, and written back there.
      const kept = outside.get(BigInt(seq)) ?? hooks.base?.(BigInt(seq));
      if (!kept) continue;
      event = outside.get(BigInt(seq)) ?? { ...kept };
      outside.set(BigInt(seq), event);
    } else {
      event = state.log[at]!;
      if (!copied.has(event)) {
        event = { ...event };
        copied.add(event);
        state.log[at] = event;
      }
    }
    event.writes = walk(event.writes);
    event.args = walk(event.args);
    event.result = walk(event.result);
    event.declassify = walk(event.declassify);
    event.schedule = walk(event.schedule);
  }
  // A place in the state is the collection, and the row after it when the marks sit in a row.
  const held = new Map<string, string[] | null>();
  for (const place of named("name:")) {
    const cut = place.indexOf(":");
    const name = cut < 0 ? place : place.slice(0, cut);
    const rows = held.get(name);
    if (cut < 0 || rows === null) held.set(name, null);
    else held.set(name, [...(rows ?? []), place.slice(cut + 1)]);
  }
  for (const [name, rows] of held) {
    const value = state.shared.get(name);
    if (value) state.shared.set(name, rows ? redactRows(value, rows, walk) : walk(value));
  }
  const redactJob = (job: Crossing): Crossing => ({
    ...job,
    args: job.args.map(walk),
    elseArgs: job.elseArgs.map(walk),
    thenArgs: job.thenArgs.map(walk),
  });
  // A key may hold colons itself, so a message is matched by its whole place, with or without a row after it.
  const sent = named("msg:");
  const carries = (job: Crossing) => sent.some((place) => place === job.key || place.startsWith(`${job.key}:`));
  state.outbox = Outbox.from(state.outbox.toArray().map((job) => (carries(job) ? redactJob(job) : job)));
  if (state.lastCrossing) state.lastCrossing = redactJob(state.lastCrossing);
  state.pending = state.pending.map((job) => ({ ...job, args: job.args.map(walk) }));
  state.forgetDone.add(idKey(id));
  hooks.drop(id);
}

// The log written whole, with a new salt that the journal keeps only once the file holds it: if the write fails,
// the next append is still summed with the salt of the file that is there.
function storeWhole(state: Journal, store: (bytes: Uint8Array) => void) {
  const previous = state.salt;
  const bytes = journalBytes(state);
  try {
    store(bytes);
  } catch (err) {
    state.salt = previous;
    throw err;
  }
}

function journalBytes(state: Journal): Uint8Array {
  // A log written whole has a salt, a new one each time, so frames copied from an older file never sum right.
  state.salt = new Uint8Array(randomBytes(16));
  const parts = [LOG_MAGIC, u32bytes(state.log.length), frame(encode(logRoot(state, []))), ...state.log.map((event) => frame(encode(sealed(state, eventValue(event))), state.salt))];
  const len = parts.reduce((sum, part) => sum + part.length, 0);
  const out = new Uint8Array(len);
  let at = 0;
  for (const part of parts) {
    out.set(part, at);
    at += part.length;
  }
  return out;
}

function logRoot(state: Journal, events: Value[]): Value {
  const accounts: Record<string, Value> = {};
  for (const [token, id] of state.accounts) accounts[token] = id;
  const gates: Record<string, Value> = {};
  for (const [name, id] of state.gateIds) gates[name] = id;
  return rec({
    k: vtext("skelpy-log"),
    salt: vtext(state.salt ? hexOf(state.salt) : ""),
    format: vint(LOG_FORMAT),
    header: {
      t: "list",
      xs: state.header.records.map((record) => rec({
        name: vtext(record.name),
        version: vint(record.version),
        hash: vtext(record.hash),
        fields: { t: "list", xs: (record.fields ?? []).map((item) => vtext(item)) },
      })),
    },
    next: vint(state.nextId),
    seq: vint(state.seq),
    time: vint(state.time),
    accounts: rec(accounts),
    gates: rec(gates),
    events: { t: "list", xs: events },
    forgotten: { t: "list", xs: [...state.forgetDone].map((key) => vtext(key)) },
  });
}

// The last time a checkpoint keeps for `kind:name`, where the name may be one the program gives with `was`.
function lastOf(start: CheckpointData | undefined, renames: Map<string, string>, wanted: string): bigint | undefined {
  if (!start) return undefined;
  for (const [key, at] of start.everyLast) {
    const colon = key.indexOf(":");
    const name = key.slice(colon + 1);
    if (`${key.slice(0, colon)}:${renames.get(name) ?? name}` === wanted) return at;
  }
  return undefined;
}

// The state a checkpoint keeps, under the names the program gives it now and at the versions of its records now.
function checkpointShared(prog: Program, start: CheckpointData): Map<string, Value> {
  const out = new Map<string, Value>();
  for (const [name, value] of start.shared) out.set(prog.renames.get(name) ?? name, migrateValue(prog, renameValue(prog.renames, value), renameSchema(prog, start.schema)));
  return out;
}

function renameSchema(prog: Program, schema: Record<string, number>): Record<string, number> {
  const out: Record<string, number> = {};
  for (const [name, version] of Object.entries(schema)) out[prog.renames.get(name) ?? name] = version;
  return out;
}

function migrateValue(prog: Program, value: Value, schema: Record<string, number> | undefined): Value {
  if (value.t === "list" || value.t === "some" || value.t === "personal") {
    return mapContainers(value, (child) => migrateValue(prog, child, schema)) ?? value;
  }
  if (value.t !== "rec" || !value.type) return value;
  const type = value.type;
  let current = value;
  let version = value.ver ?? schema?.[type] ?? prog.version.get(type) ?? 1;
  while (version < (prog.version.get(type) ?? 1)) {
    const step = prog.migrates.find((item) => item.record === type && item.from === version && item.to === version + 1);
    if (!step) break;
    const env = new Map<string, Value>();
    for (const [key, fieldValue] of current.f) env.set(key, reveal(fieldValue) ?? NONE);
    const next = evalExpr(step.body, env, { recordVersion: () => step.to });
    // The organisation a row belongs to, which the compiler adds to it, goes from the row before to the row after,
    // unless the step says it, as for rows written before the program had a tenant.
    const kept = prog.tenant ? current.f.find(([key]) => key === prog.tenant!.field) : undefined;
    const carried = next.t === "rec" && kept && !next.f.some(([key]) => key === prog.tenant!.field) ? { ...next, f: [...next.f, kept] } : next;
    current = carried.t === "rec" ? { ...carried, type, ver: step.to } : current;
    version = step.to;
  }
  return current;
}

// What a write in the log does to a collection is kept in `folds` until the log has been read, so that
// the patches of a long log are applied to one list that is followed by id, not to a copy of it each time.
function applyLogged(shared: Map<string, Value>, folds: Map<string, RowFold>, name: string, value: Value, prog: Program, schema: Record<string, number> | undefined) {
  if (!isRowPatch(value)) {
    folds.delete(name);
    shared.set(name, migrateValue(prog, committedValue(value), schema));
    return;
  }
  const rows = field(value, "rows");
  const xs = rows?.t === "list"
    ? rows.xs.map((item) => {
        if (item.t !== "rec") return item;
        const id = field(item, "id") ?? NONE;
        const before = field(item, "before") ?? NONE;
        const after = field(item, "after") ?? NONE;
        return rec({ id, before: migrateValue(prog, before, schema), after: migrateValue(prog, after, schema) });
      })
    : [];
  let fold = folds.get(name);
  if (!fold) {
    fold = new RowFold(shared.get(name));
    folds.set(name, fold);
  }
  fold.apply(rec({ k: vtext("rows"), rows: { t: "list", xs } }));
}

function committedValue(value: Value): Value {
  if (value.t !== "rec") return value;
  const before = value.f.find((pair) => pair[0] === "before");
  const after = value.f.find((pair) => pair[0] === "after");
  if (before && after && value.f.length === 2) return after[1];
  return value;
}

// The identity of a gate: the same on every node of a cluster and in every log, as the clock's and the operator's
// are, so a message one node took and another ran is the gate's wherever it is read.
export function gateId(name: string): Value {
  return { t: "id", b: new Uint8Array(createHash("sha256").update(`skelpy-gate\0${name}`).digest().subarray(0, 16)) };
}
