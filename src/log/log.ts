import { decode, decodeFrames } from "../value/codec.ts";
import type { SchemaHeader } from "../check/schema.ts";
import { equal, field, hasField, idKey, rec, vint, vtext, NONE, type Value } from "../value/value.ts";

export type Event = {
  seq: bigint;
  time: bigint;
  caller: Value;
  name: string;
  args: Value;
  result: Value;
  reads: Value;
  writes: Value;
  schema: Record<string, number>;
  schedule: Value;
  gateKey: string;
  declassify: Value;
};

export type PendingJob = { name: string; args: Value[]; at: bigint };

export const CROSS = "cross\0";

export function carriedKey(gate: string): string {
  if (!gate.startsWith(CROSS)) return "";
  const body = gate.slice(CROSS.length);
  const cut = body.indexOf("\0");
  return cut < 0 ? body : body.slice(0, cut);
}

export type Crossing = {
  intent: bigint;
  ord: number;
  source: string;
  callerKey: string;
  from: string;
  name: string;
  args: Value[];
  key: string;
  elseName: string;
  elseArgs: Value[];
  at: bigint;
};

export type LogSnapshot = {
  time: bigint;
  seq: bigint;
  state: Map<string, Value>;
  pending: PendingJob[];
  gateKeys: string[];
  crossings: Crossing[];
};

export const LOG_MAGIC = new Uint8Array([0x53, 0x4b, 0x4c, 0x33]);
export const LOG_MAGIC_V2 = new Uint8Array([0x53, 0x4b, 0x4c, 0x32]);
export const CRC = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c;
  }
  return table;
})();

export function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) c = CRC[(c ^ bytes[i]!) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

export function sameMagic(bytes: Uint8Array, magic: Uint8Array): boolean {
  return bytes.length >= 4 && magic.every((byte, i) => bytes[i] === byte);
}

export function hasMagic(bytes: Uint8Array): boolean {
  return sameMagic(bytes, LOG_MAGIC) || sameMagic(bytes, LOG_MAGIC_V2);
}

export function u32bytes(n: number): Uint8Array {
  const out = new Uint8Array(4);
  new DataView(out.buffer).setUint32(0, n, true);
  return out;
}

export function frame(payload: Uint8Array): Uint8Array {
  const out = new Uint8Array(8 + payload.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, payload.length, true);
  out.set(payload, 4);
  view.setUint32(4 + payload.length, crc32(out.subarray(0, 4 + payload.length)), true);
  return out;
}

export function u32at(buf: Uint8Array, offset: number): number {
  return new DataView(buf.buffer, buf.byteOffset + offset, 4).getUint32(0, true);
}

export function logValue(value: Value): boolean {
  if (value.t !== "rec") return false;
  const kind = field(value, "k");
  if (kind?.t === "text" && kind.s === "skelpy-log") return true;
  return field(value, "seq")?.t === "int" && field(value, "name")?.t === "text";
}

export function readFrame(buf: Uint8Array, at: number): { ok: true; value: Value; next: number } | { ok: false } | null {
  if (buf.length - at < 8) return null;
  const length = u32at(buf, at);
  if (buf.length - at < 8 + length) return null;
  const crc = u32at(buf, at + 4 + length);
  if (crc32(buf.subarray(at, at + 4 + length)) !== crc) return { ok: false };
  try {
    const value = decode(buf.subarray(at + 4, at + 4 + length));
    if (!logValue(value)) return { ok: false };
    return { ok: true, value, next: at + 8 + length };
  } catch {
    return { ok: false };
  }
}

export function laterFrame(buf: Uint8Array, from: number): boolean {
  for (let j = from; j + 8 <= buf.length; j++) {
    const found = readFrame(buf, j);
    if (found?.ok) return true;
  }
  return false;
}

export function isHeader(value: Value): boolean {
  const kind = field(value, "k");
  return kind?.t === "text" && kind.s === "skelpy-log";
}

export function countTail(buf: Uint8Array, from: number): number {
  let records = 0;
  let at = from;
  while (at < buf.length) {
    records++;
    if (buf.length - at < 8) break;
    const length = u32at(buf, at);
    const next = at + 8 + length;
    if (length > buf.length || next > buf.length || next <= at) break;
    at = next;
  }
  return records;
}

export function lostEvents(buf: Uint8Array, values: Value[], end: number, committed: number | null): number {
  const loaded = values.filter((value) => !isHeader(value)).length;
  const tail = end < buf.length ? countTail(buf, end) : 0;
  const missing = committed === null ? 0 : Math.max(0, committed - loaded);
  return Math.max(missing, tail);
}

export function scanFrames(buf: Uint8Array): { values: Value[]; end: number; lost: number } {
  const version3 = sameMagic(buf, LOG_MAGIC);
  if (version3 && buf.length < 8) return { values: [], end: 0, lost: buf.length > 0 ? 1 : 0 };
  const committed = version3 ? u32at(buf, 4) : null;
  const values: Value[] = [];
  let at = version3 ? 8 : 4;
  while (at < buf.length) {
    const found = readFrame(buf, at);
    if (found?.ok) {
      if (found.next <= at) throw new Error(`unreadable log record at byte ${at}`);
      values.push(found.value);
      at = found.next;
      continue;
    }
    if (laterFrame(buf, at + 1)) throw new Error(`unreadable log record at byte ${at}`);
    return { values, end: at, lost: lostEvents(buf, values, at, committed) };
  }
  return { values, end: at, lost: lostEvents(buf, values, at, committed) };
}

export function legacyFrames(buf: Uint8Array): { values: Value[]; end: number; lost: number } {
  const decoded = decodeFrames(buf);
  return { values: decoded.values, end: decoded.end, lost: decoded.end < buf.length ? 1 : 0 };
}

export function eventValue(event: Event): Value {
  const schema: Record<string, Value> = {};
  for (const [name, version] of Object.entries(event.schema)) schema[name] = vint(version);
  return rec({
    seq: vint(event.seq),
    time: vint(event.time),
    caller: event.caller,
    name: vtext(event.name),
    args: event.args,
    result: event.result,
    reads: event.reads,
    writes: event.writes,
    schema: rec(schema),
    schedule: event.schedule?.t === "list" ? event.schedule : { t: "list", xs: [] },
    gate: vtext(event.gateKey ?? ""),
    declassify: event.declassify ?? NONE,
  });
}

export function eventFrom(value: Value): Event {
  const schema: Record<string, number> = {};
  const raw = field(value, "schema");
  if (raw?.t === "rec") for (const [name, version] of raw.f) if (version.t === "int") schema[name] = Number(version.n);
  return {
    seq: intOf(value, "seq"),
    time: intOf(value, "time"),
    caller: field(value, "caller") ?? NONE,
    name: textOf(value, "name"),
    args: field(value, "args") ?? { t: "list", xs: [] },
    result: field(value, "result") ?? NONE,
    reads: field(value, "reads") ?? { t: "list", xs: [] },
    writes: field(value, "writes") ?? rec({}),
    schema,
    schedule: field(value, "schedule") ?? { t: "list", xs: [] },
    gateKey: textOf(value, "gate"),
    declassify: field(value, "declassify") ?? NONE,
  };
}

export function readHeader(root: Value): SchemaHeader {
  const list = field(root, "header");
  const records = list?.t === "list"
    ? list.xs.map((item) => ({ name: textOf(item, "name"), version: Number(intOf(item, "version")), hash: textOf(item, "hash") }))
    : [];
  return { records };
}

export function snapshotValue(snapshot: LogSnapshot | null): Value {
  if (!snapshot) return NONE;
  const state: Record<string, Value> = {};
  for (const [name, value] of snapshot.state) state[name] = value;
  return rec({
    time: vint(snapshot.time),
    seq: vint(snapshot.seq),
    state: rec(state),
    pending: {
      t: "list",
      xs: snapshot.pending.map((job) => rec({ name: vtext(job.name), args: { t: "list", xs: job.args }, at: vint(job.at) })),
    },
    gates: { t: "list", xs: snapshot.gateKeys.map((key) => vtext(key)) },
    crossings: { t: "list", xs: snapshot.crossings.map(crossingValue) },
  });
}

export function snapshotFrom(value: Value | undefined): LogSnapshot | null {
  if (!value || value.t !== "rec") return null;
  const time = field(value, "time");
  const seq = field(value, "seq");
  const state = new Map<string, Value>();
  const raw = field(value, "state");
  if (raw?.t === "rec") for (const [name, item] of raw.f) state.set(name, item);
  const pending = field(value, "pending");
  const gates = field(value, "gates");
  return {
    time: time?.t === "int" ? time.n : 0n,
    seq: seq?.t === "int" ? seq.n : 0n,
    state,
    pending: pending?.t === "list"
      ? pending.xs.map((job) => ({
          name: textOf(job, "name"),
          args: field(job, "args")?.t === "list" ? field(job, "args")!.xs : [],
          at: intOf(job, "at"),
        }))
      : [],
    gateKeys: gates?.t === "list" ? gates.xs.flatMap((item) => (item.t === "text" ? [item.s] : [])) : [],
    crossings: crossingList(field(value, "crossings")),
  };
}

export function crossingValue(job: Crossing): Value {
  return rec({
    intent: vint(job.intent),
    ord: vint(BigInt(job.ord)),
    source: vtext(job.source),
    caller: vtext(job.callerKey),
    from: vtext(job.from),
    name: vtext(job.name),
    args: { t: "list", xs: job.args },
    key: vtext(job.key),
    undo: vtext(job.elseName),
    undoArgs: { t: "list", xs: job.elseArgs },
    at: vint(job.at),
  });
}

export function crossingList(value: Value | undefined): Crossing[] {
  if (value?.t !== "list") return [];
  return value.xs.map((job) => ({
    intent: intOf(job, "intent"),
    ord: Number(intOf(job, "ord")),
    source: textOf(job, "source"),
    callerKey: textOf(job, "caller"),
    from: textOf(job, "from"),
    name: textOf(job, "name"),
    args: field(job, "args")?.t === "list" ? field(job, "args")!.xs : [],
    key: textOf(job, "key"),
    elseName: textOf(job, "undo"),
    elseArgs: field(job, "undoArgs")?.t === "list" ? field(job, "undoArgs")!.xs : [],
    at: intOf(job, "at"),
  }));
}

export function foldCrossings(events: Event[], open: Crossing[], done: Set<string>): Crossing[] {
  let box = open.filter((job) => !done.has(job.key));
  for (const event of events) {
    if (event.gateKey.startsWith(CROSS)) {
      const key = carriedKey(event.gateKey);
      done.add(key);
      box = box.filter((job) => job.key !== key);
    }
    const ops = event.schedule?.t === "list" ? event.schedule.xs : [];
    let ord = 0;
    for (const op of ops) {
      const kind = textOf(op, "op");
      if (kind === "stop") {
        const name = textOf(op, "name");
        const args = field(op, "args")?.t === "list" ? field(op, "args")!.xs : [];
        box = box.filter((job) => job.name !== name || !sameArgs(job.args, args));
      }
      if (kind === "after" && textOf(op, "key")) {
        const key = textOf(op, "key");
        if (!done.has(key) && !box.some((job) => job.intent === event.seq && job.key === key)) box.push(crossingFrom(event, op, ord));
        ord++;
      }
    }
  }
  return box;
}

export function crossingFrom(event: Event, op: Value, ord: number): Crossing {
  return {
    intent: event.seq,
    ord,
    source: event.name,
    callerKey: idKey(event.caller),
    from: textOf(op, "from"),
    name: textOf(op, "name"),
    args: field(op, "args")?.t === "list" ? field(op, "args")!.xs : [],
    key: textOf(op, "key"),
    elseName: textOf(op, "undo"),
    elseArgs: field(op, "undoArgs")?.t === "list" ? field(op, "undoArgs")!.xs : [],
    at: intOf(op, "at"),
  };
}

export function crossingText(value: Value): string | null {
  if (value.t === "text") return `t:${value.s}`;
  if (value.t === "int") return `i:${value.n}`;
  if (value.t === "id") return `d:${idKey(value)}`;
  return null;
}

export function touches(event: Event, name: string): boolean {
  if (event.writes.t !== "rec") return false;
  return event.writes.f.some(([key, value]) => key === name || hasField(value, name));
}

export function applySchedule(ops: Value[], pending: PendingJob[]) {
  let open = pending;
  for (const op of ops) {
    const kind = textOf(op, "op");
    const name = textOf(op, "name");
    const args = field(op, "args")?.t === "list" ? field(op, "args")!.xs : [];
    if (kind === "after" && !textOf(op, "key")) open = [...open, { name, args, at: intOf(op, "at") }];
    if (kind === "stop") open = open.filter((job) => job.name !== name || !sameArgs(job.args, args));
  }
  return open;
}

export function replayPending(log: Event[], open: PendingJob[] = []): PendingJob[] {
  for (const event of log) {
    const ops = event.schedule?.t === "list" ? event.schedule.xs : [];
    open = applySchedule(ops, open);
    const fired = event.args?.t === "list" ? event.args.xs : [];
    open = open.filter((job) => !(job.name === event.name && sameArgs(job.args, fired) && job.at <= event.time));
  }
  return open;
}

export function textOf(value: Value | undefined, name: string): string {
  const found = value ? field(value, name) : undefined;
  return found?.t === "text" ? found.s : "";
}

export function intOf(value: Value | undefined, name: string): bigint {
  const found = value ? field(value, name) : undefined;
  return found?.t === "int" ? found.n : 0n;
}

export function sameArgs(a: Value[], b: Value[]): boolean {
  return a.length === b.length && a.every((value, i) => equal(value, b[i]!));
}
