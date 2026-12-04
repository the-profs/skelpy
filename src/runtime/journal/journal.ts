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
  applyRowPatch,
  foldCrossings,
  frame,
  hasMagic,
  isRowPatch,
  legacyFrames,
  LOG_MAGIC,
  readHeader,
  replayPending,
  scanFrames,
  snapshotFrom,
  snapshotValue,
  u32bytes,
  type Crossing,
  type Event,
  type LogSnapshot,
  type PendingJob,
} from "../../log/log.ts";
import { crossingOrders } from "./crossing.ts";
import { redactValue } from "../../value/personal.ts";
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
  rewrite: boolean;
  logCut: { bytes: number; events: number } | null;
  readonly autoDeliver: boolean;
  lastCrossing: Crossing | null;
  nextOrd: Map<string, number>;
  crossHash: Map<string, string>;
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
  const header = readHeader(root);
  assertSchema(state.prog, header);
  const embedded = field(root, "events");
  const embeddedEvents = embedded?.t === "list" ? embedded.xs : [];
  state.log = (embeddedEvents.length > 0 ? embeddedEvents : frames.slice(1)).map(eventFrom);
  const seq = field(root, "seq");
  const time = field(root, "time");
  const next = field(root, "next");
  if (seq?.t === "int") state.seq = seq.n;
  if (time?.t === "int") state.time = time.n;
  if (next?.t === "int") state.nextId = Number(next.n);
  state.accounts.clear();
  const accounts = field(root, "accounts");
  if (accounts?.t === "rec") for (const [token, id] of accounts.f) state.accounts.set(token, id);
  const gates = field(root, "gates");
  if (gates?.t === "rec") for (const [name, id] of gates.f) state.gateIds.set(name, id);
  for (const gate of state.prog.gates) if (!state.gateIds.has(gate.name)) state.gateIds.set(gate.name, vid(state.nextId++));
  state.compacted = snapshotFrom(field(root, "snapshot"));
  state.shared = foldShared(state, null);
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
  return end;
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
  };
  state.log = state.log.filter((event) => event.seq > untilSeq);
  state.pending = replayPending(state.log, pending);
  state.gateKeys = new Set([...gateKeys, ...state.log.map((event) => event.gateKey).filter((key) => key.length > 0)]);
  state.doneCross = new Set([...state.gateKeys].filter((key) => key.startsWith(CROSS)).map(carriedKey));
  state.outbox = foldCrossings(state.log, crossings, state.doneCross, state.crossHash);
  hooks.reindex();
  hooks.save();
}

export function revertForgets(state: Journal, ids: Value[], reindex: () => void): () => void {
  const log = state.log;
  const shared = new Map(state.shared);
  const outbox = state.outbox;
  const pending = state.pending;
  const compacted = state.compacted;
  const lastCrossing = state.lastCrossing;
  const forgetDone = new Set(state.forgetDone);
  state.log = log.map((event) => ({ ...event }));
  for (const id of ids) redactId(state, id, reindex);
  return () => {
    state.log = log;
    state.shared = shared;
    state.outbox = outbox;
    state.pending = pending;
    state.compacted = compacted;
    state.lastCrossing = lastCrossing;
    state.forgetDone = forgetDone;
    reindex();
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
  if (!rewrite && event && io.append && state.durable > 0 && state.durable === state.log.length - 1) {
    io.append(frame(encode(eventValue(event))));
    state.durable = state.log.length;
    io.count?.(state.log.length);
    return;
  }
  io.store?.(journalBytes(state));
  state.durable = state.log.length;
}

export function foldShared(state: Journal, until: bigint | null): Map<string, Value> {
  if (state.compacted && until !== null && until < state.compacted.time) {
    throw new Error("instant is outside the compaction window");
  }
  const shared = new Map<string, Value>();
  const fromSnapshot = state.compacted && (until === null || until >= state.compacted.time);
  if (fromSnapshot && state.compacted) for (const [name, value] of state.compacted.state) shared.set(name, value);
  else for (const item of state.prog.shared.values()) shared.set(item.name, evalExpr(item.init, new Map()));
  for (const event of state.log) {
    if (until !== null && event.time > until) break;
    if (state.compacted && event.seq <= state.compacted.seq) continue;
    if (event.writes.t !== "rec") continue;
    for (const [name, value] of event.writes.f) applyLogged(shared, name, value, state.prog, event.schema);
  }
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

function redactId(state: Journal, id: Value, reindex: () => void) {
  const walk = (value: Value) => redactValue(value, id);
  for (const event of state.log) {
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
  for (const [key, value] of state.shared) state.shared.set(key, walk(value));
  const redactJob = (job: Crossing): Crossing => ({ ...job, args: job.args.map(walk), elseArgs: job.elseArgs.map(walk) });
  state.outbox = state.outbox.map(redactJob);
  if (state.lastCrossing) state.lastCrossing = redactJob(state.lastCrossing);
  state.pending = replayPending(state.log, state.compacted?.pending ?? []);
  reindex();
  state.forgetDone.add(idKey(id));
}

function journalBytes(state: Journal): Uint8Array {
  const parts = [LOG_MAGIC, u32bytes(state.log.length), frame(encode(logRoot(state, []))), ...state.log.map((event) => frame(encode(eventValue(event))))];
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
    header: {
      t: "list",
      xs: state.header.records.map((record) => rec({ name: vtext(record.name), version: vint(record.version), hash: vtext(record.hash) })),
    },
    next: vint(state.nextId),
    seq: vint(state.seq),
    time: vint(state.time),
    accounts: rec(accounts),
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

function applyLogged(shared: Map<string, Value>, name: string, value: Value, prog: Program, schema: Record<string, number> | undefined) {
  if (!isRowPatch(value)) {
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
  const current = shared.get(name) ?? { t: "list", xs: [] };
  shared.set(name, applyRowPatch(current, rec({ k: vtext("rows"), rows: { t: "list", xs } })));
}

function committedValue(value: Value): Value {
  if (value.t !== "rec") return value;
  const before = value.f.find((pair) => pair[0] === "before");
  const after = value.f.find((pair) => pair[0] === "after");
  if (before && after && value.f.length === 2) return after[1];
  return value;
}
