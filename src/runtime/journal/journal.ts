import { randomBytes } from "crypto";
import type { Program } from "../../check/program.ts";
import { assertSchema, type SchemaHeader } from "../../check/schema.ts";
import { encode } from "../../value/codec.ts";
import { evalExpr } from "../../eval/eval.ts";
import type { SExpr } from "../../syntax/expr.ts";
import {
  CROSS,
  carriedKey,
  foreignDeliveries,
  eventFrom,
  eventValue,
  RowFold,
  foldCrossings,
  frame,
  accountFrame,
  isKeyFrame,
  saltOf,
  keyFrame,
  hasMagic,
  isAccount,
  isRowPatch,
  legacyFrames,
  callKey,
  LOG_FORMAT,
  LOG_MAGIC,
  readHeader,
  replayPending,
  scanFrames,
  snapshotFrom,
  snapshotValue,
  textOf,
  u32bytes,
  type Crossing,
  type Event,
  type LogSnapshot,
  type PendingJob,
} from "../../log/log.ts";
import { crossingOrders } from "./crossing.ts";
import { tokenKey } from "../call/admit.ts";
import { redactValue } from "../../value/personal.ts";
import { carryRows, rowsWritten } from "../../value/rows.ts";
import { field, idKey, mapContainers, rec, reveal, vint, vtext, vid, NONE, type Value } from "../../value/value.ts";

export type EveryJob = { name: string; args: SExpr[]; ms: number; at: bigint };

export type Journal = {
  readonly prog: Program;
  readonly header: SchemaHeader;
  log: Event[];
  compacted: LogSnapshot | null;
  seq: bigint;
  time: bigint;
  nextId: number;
  readonly accounts: Map<string, Value>;
  readonly gateIds: Map<string, Value>;
  shared: Map<string, Value>;
  pending: PendingJob[];
  gateKeys: Set<string>;
  doneCross: Set<string>;
  outbox: Crossing[];
  forgetDone: Set<string>;
  readonly everyNext: EveryJob[];
  durable: number;
  // The file starts with the frame that says what the log is, so what comes next can be appended to it.
  headed: boolean;
  rewrite: boolean;
  logCut: { bytes: number; events: number } | null;
  readonly autoDeliver: boolean;
  lastCrossing: Crossing | null;
  nextOrd: Map<string, number>;
  crossHash: Map<string, string>;
  // The key of each person whose values have entered a hash, by the person's id. `forget` deletes it.
  readonly subjectKeys: Map<string, string>;
  // The salt of the frames after the root, or null for a log written before there was one.
  salt: Uint8Array | null;
};

export function exportJournal(state: Journal): Uint8Array {
  return encode(logRoot(state, state.log.map(eventValue)));
}

export function ingestLog(state: Journal, bytes: Uint8Array, hooks: { reindex(): void; deliver(): void }): number {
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
  const header = readHeader(root);
  assertSchema(state.prog, header);
  state.salt = saltOf(root) ?? null;
  const embedded = field(root, "events");
  const embeddedEvents = embedded?.t === "list" ? embedded.xs : [];
  const rest = frames.slice(1);
  const visitors = rest.filter(isAccount);
  state.log = (embeddedEvents.length > 0 ? embeddedEvents : rest.filter((value) => !isAccount(value) && !isKeyFrame(value))).map(eventFrom);
  state.subjectKeys.clear();
  const keys = field(root, "keys");
  if (keys?.t === "rec") for (const [subject, key] of keys.f) if (key.t === "text") state.subjectKeys.set(subject, key.s);
  for (const item of rest.filter(isKeyFrame)) state.subjectKeys.set(textOf(item, "subject"), textOf(item, "key"));
  const seq = field(root, "seq");
  const time = field(root, "time");
  const next = field(root, "next");
  if (seq?.t === "int") state.seq = seq.n;
  if (time?.t === "int") state.time = time.n;
  // The header says where the log stood when it was last written whole. What was appended since is later.
  for (const event of state.log) {
    if (event.seq > state.seq) state.seq = event.seq;
    if (event.time > state.time) state.time = event.time;
  }
  if (next?.t === "int") state.nextId = Number(next.n);
  state.accounts.clear();
  const accounts = field(root, "accounts");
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
  if (gates?.t === "rec") {
    for (const [name, id] of gates.f) {
      state.gateIds.set(name, id);
      given.add(name);
    }
  }
  state.compacted = snapshotFrom(field(root, "snapshot"));
  state.shared = foldShared(state, null);
  // A log from before the next identity was kept with each commit does not say what was handed out since it
  // was last written whole, so it is read for the largest one.
  if (state.log.some((event) => event.next < 0)) state.nextId = Math.max(state.nextId, idFloor(state));
  // A gate that the log does not know is new to this program. It gets an identity that nobody has, and not the one
  // the world made for it before it read the log, which a person may already hold.
  for (const gate of state.prog.gates) {
    if (given.has(gate.name)) continue;
    state.gateIds.set(gate.name, vid(state.nextId++));
    state.rewrite = true;
  }
  state.pending = replayPending(state.log, state.compacted?.pending ?? []);
  const kept = state.compacted?.gateKeys ?? [];
  state.gateKeys = new Set([...kept, ...state.log.map((event) => event.gateKey).filter((key) => key.length > 0)]);
  state.doneCross = new Set([...state.gateKeys].filter((key) => key.startsWith(CROSS)).map(carriedKey));
  state.crossHash = new Map((state.compacted?.hashes ?? []).map((item) => [item.key, item.hash]));
  state.outbox = foldCrossings(state.log, state.compacted?.crossings ?? [], state.doneCross, state.crossHash);
  const forgotten = field(root, "forgotten");
  if (forgotten?.t === "list") {
    for (const item of forgotten.xs) if (item.t === "text") state.forgetDone.add(item.s);
  }
  hooks.reindex();
  state.nextOrd = crossingOrders(state.log);
  if (state.autoDeliver) hooks.deliver();
  for (const job of state.everyNext) {
    const last = [...state.log].reverse().find((event) => event.name === job.name);
    job.at = (last?.time ?? state.time) + BigInt(job.ms);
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
  io.store(journalBytes(state));
  state.rewrite = false;
  state.durable = state.log.length;
  state.headed = true;
}

export function persistKey(
  state: Journal,
  subject: string,
  key: string,
  io: { append: ((bytes: Uint8Array) => void) | null; store: ((bytes: Uint8Array) => void) | null },
) {
  if (io.append && state.headed && !state.rewrite) {
    io.append(keyFrame(subject, key, state.salt));
    return;
  }
  if (!io.store) return;
  io.store(journalBytes(state));
  state.rewrite = false;
  state.durable = state.log.length;
  state.headed = true;
}

export function compactJournal(state: Journal, untilSeq: bigint, hooks: { reindex(): void; save(): void }) {
  const dropped = state.log.filter((event) => event.seq <= untilSeq);
  if (dropped.length === 0) return;
  const cutoff = dropped.at(-1)!;
  const shared = foldShared(state, cutoff.time);
  const pending = replayPending(dropped, state.compacted?.pending ?? []);
  const gateKeys = [...(state.compacted?.gateKeys ?? []), ...dropped.map((event) => event.gateKey).filter((key) => key.length > 0)];
  const folded = new Set(gateKeys.filter((key) => key.startsWith(CROSS)).map(carriedKey));
  const crossings = foldCrossings(dropped, state.compacted?.crossings ?? [], folded, state.crossHash);
  const deliveries = foreignDeliveries(dropped, state.compacted?.deliveries ?? []);
  state.compacted = {
    time: cutoff.time,
    seq: cutoff.seq,
    state: shared,
    pending,
    gateKeys,
    crossings,
    hashes: [...state.crossHash].map(([key, hash]) => ({ key, hash })),
    deliveries,
    calls: [...(state.compacted?.calls ?? []), ...dropped.filter((event) => event.call).map((event) => callKey(event.caller, event.call))],
  };
  state.log = state.log.filter((event) => event.seq > untilSeq);
  state.pending = replayPending(state.log, pending);
  state.gateKeys = new Set([...gateKeys, ...state.log.map((event) => event.gateKey).filter((key) => key.length > 0)]);
  state.doneCross = new Set([...state.gateKeys].filter((key) => key.startsWith(CROSS)).map(carriedKey));
  state.outbox = foldCrossings(state.log, crossings, state.doneCross, state.crossHash);
  hooks.reindex();
  hooks.save();
}

// Where the marks of a person are, as the index of marks knows them: `log:<seq>` is an event,
// `name:<collection>` is the state, and `msg:<key>` is a message not yet delivered. `drop` takes the
// person out of the index once they are cleared.
export type ForgetHooks = { where(id: Value): string[]; drop(id: Value): void; reindex(): void };

export function revertForgets(state: Journal, ids: Value[], hooks: ForgetHooks): () => void {
  const log = state.log;
  const shared = new Map(state.shared);
  const outbox = state.outbox;
  const pending = state.pending;
  const compacted = state.compacted;
  const lastCrossing = state.lastCrossing;
  const forgetDone = new Set(state.forgetDone);
  const keys = new Map(state.subjectKeys);
  // The events that hold a mark are copied before they are cleared, and every other event is the
  // same object as before.
  state.log = log.slice();
  const copied = new Set<Event>();
  for (const id of ids) redactId(state, id, hooks, copied);
  // Without its key, a hash that held one of the person's values cannot be matched to it any more.
  for (const id of ids) state.subjectKeys.delete(idKey(id));
  return () => {
    state.subjectKeys.clear();
    for (const [subject, key] of keys) state.subjectKeys.set(subject, key);
    state.log = log;
    state.shared = shared;
    state.outbox = outbox;
    state.pending = pending;
    state.compacted = compacted;
    state.lastCrossing = lastCrossing;
    state.forgetDone = forgetDone;
    hooks.reindex();
  };
}

export function persistJournal(
  state: Journal,
  event: Event | undefined,
  io: {
    append: ((bytes: Uint8Array) => void) | null;
    store: ((bytes: Uint8Array) => void) | null;
    count: ((events: number) => void) | null;
  },
) {
  const rewrite = state.rewrite;
  state.rewrite = false;
  if (!rewrite && event && io.append && state.headed && state.durable === state.log.length - 1) {
    io.append(frame(encode(eventValue(event)), state.salt));
    state.durable = state.log.length;
    io.count?.(state.log.length);
    return;
  }
  io.store?.(journalBytes(state));
  state.durable = state.log.length;
  if (io.store) state.headed = true;
}

export function foldShared(state: Journal, until: bigint | null): Map<string, Value> {
  if (state.compacted && until !== null && until < state.compacted.time) {
    throw new Error("instant is outside the compaction window");
  }
  const shared = new Map<string, Value>();
  const folds = new Map<string, RowFold>();
  const fromSnapshot = state.compacted && (until === null || until >= state.compacted.time);
  // A snapshot holds rows as they were when it was made, each with its version, so it is migrated as the log is.
  if (fromSnapshot && state.compacted) for (const [name, value] of state.compacted.state) shared.set(name, migrateValue(state.prog, value, undefined));
  else for (const item of state.prog.shared.values()) shared.set(item.name, evalExpr(item.init, new Map()));
  for (const event of state.log) {
    if (until !== null && event.time > until) break;
    if (state.compacted && event.seq <= state.compacted.seq) continue;
    if (event.writes.t !== "rec") continue;
    for (const [name, value] of event.writes.f) applyLogged(shared, folds, name, value, state.prog, event.schema);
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
function redactId(state: Journal, id: Value, hooks: ForgetHooks, copied: Set<Event>) {
  const walk = (value: Value) => redactValue(value, id);
  const places = hooks.where(id);
  const named = (prefix: string) => places.filter((place) => place.startsWith(prefix)).map((place) => place.slice(prefix.length));
  // A collection inside a value adds `:<id>` to a place, so the seq is what stands before the first colon.
  for (const seq of new Set(named("log:").map((place) => place.split(":")[0]!))) {
    const at = eventAt(state.log, BigInt(seq));
    if (at < 0) continue;
    let event = state.log[at]!;
    if (!copied.has(event)) {
      event = { ...event };
      copied.add(event);
      state.log[at] = event;
    }
    event.writes = walk(event.writes);
    event.args = walk(event.args);
    event.result = walk(event.result);
    event.declassify = walk(event.declassify);
    event.schedule = walk(event.schedule);
  }
  if (state.compacted) {
    const snap = new Map<string, Value>();
    for (const [key, value] of state.compacted.state) snap.set(key, walk(value));
    state.compacted = {
      ...state.compacted,
      state: snap,
      pending: state.compacted.pending.map((job) => ({ ...job, args: job.args.map(walk) })),
      crossings: state.compacted.crossings.map((job) => ({ ...job, args: job.args.map(walk), elseArgs: job.elseArgs.map(walk) })),
    };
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
  const redactJob = (job: Crossing): Crossing => ({ ...job, args: job.args.map(walk), elseArgs: job.elseArgs.map(walk) });
  // A key may hold colons itself, so a message is matched by its whole place, with or without a row after it.
  const sent = named("msg:");
  const carries = (job: Crossing) => sent.some((place) => place === job.key || place.startsWith(`${job.key}:`));
  state.outbox = state.outbox.map((job) => (carries(job) ? redactJob(job) : job));
  if (state.lastCrossing) state.lastCrossing = redactJob(state.lastCrossing);
  state.pending = state.pending.map((job) => ({ ...job, args: job.args.map(walk) }));
  state.forgetDone.add(idKey(id));
  hooks.drop(id);
}

function journalBytes(state: Journal): Uint8Array {
  // A log written whole has a salt, a new one each time, so frames copied from an older file never sum right.
  state.salt = new Uint8Array(randomBytes(16));
  const parts = [LOG_MAGIC, u32bytes(state.log.length), frame(encode(logRoot(state, []))), ...state.log.map((event) => frame(encode(eventValue(event)), state.salt))];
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
    salt: vtext(state.salt ? Buffer.from(state.salt).toString("hex") : ""),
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
    keys: rec(Object.fromEntries([...state.subjectKeys].map(([subject, key]) => [subject, vtext(key)]))),
    gates: rec(gates),
    events: { t: "list", xs: events },
    snapshot: snapshotValue(state.compacted),
    forgotten: { t: "list", xs: [...state.forgetDone].map((key) => vtext(key)) },
  });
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
    current = next.t === "rec" ? { ...next, type, ver: step.to } : current;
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
