import { createHash } from "crypto";
import { decode, decodeFrames, encode } from "../value/codec.ts";
import type { SchemaHeader } from "../check/schema.ts";
import { equal, field, hasField, idKey, mapContainers, rec, reveal, vint, vtext, NONE, type Value } from "../value/value.ts";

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
  // The next identity to hand out after this commit, so that none is given twice after a restart. A log written
  // before this was kept says -1.
  next: number;
  // The id the window gave this call, so that a call sent again after a restart is answered and not run again.
  call: string;
};

// A job of `after` that is waiting, and who scheduled it, whose quota it counts in.
export type PendingJob = { name: string; args: Value[]; at: bigint; owner?: string };

// What a log holds, as a number. 1 is a log of 0.2.0, which says nothing. 2 adds accounts, call ids, and hashed cookies.
// A version that reads a log that is newer than it knows stops and says so, and does not read it as a damaged one.
export const LOG_FORMAT = 3;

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
  hash: string;
  kind: "" | "forget";
};

export type Delivery = { key: string; subjects: string[] };

export type LogSnapshot = {
  time: bigint;
  seq: bigint;
  state: Map<string, Value>;
  pending: PendingJob[];
  gateKeys: string[];
  crossings: Crossing[];
  hashes: { key: string; hash: string }[];
  deliveries: Delivery[];
  // The calls answered by the events that the snapshot replaced. They are not run again, and a window that
  // sends one of them again is told `unavailable`, since the answer went with the events.
  calls: string[];
};

// A call is known by who made it and the id its window gave it.
export function callKey(caller: Value, callId: string): string {
  return `${idKey(caller)}\0${callId}`;
}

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

// A frame after the root is summed with the log's salt first, a random value in the root. Text that a person typed
// can hold the bytes of a whole frame, but not one that sums right without the salt, which is in no window: so a
// frame found inside a cut record is never taken for one that follows it.
export function crc32(bytes: Uint8Array, salt?: Uint8Array): number {
  let c = 0xffffffff;
  if (salt) for (let i = 0; i < salt.length; i++) c = CRC[(c ^ salt[i]!) & 0xff]! ^ (c >>> 8);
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

export function frame(payload: Uint8Array, salt?: Uint8Array | null): Uint8Array {
  const out = new Uint8Array(8 + payload.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, payload.length, true);
  out.set(payload, 4);
  view.setUint32(4 + payload.length, crc32(out.subarray(0, 4 + payload.length), salt ?? undefined), true);
  return out;
}

export function u32at(buf: Uint8Array, offset: number): number {
  return new DataView(buf.buffer, buf.byteOffset + offset, 4).getUint32(0, true);
}

export function logValue(value: Value): boolean {
  if (value.t !== "rec") return false;
  const kind = field(value, "k");
  if (kind?.t === "text" && (kind.s === "skelpy-log" || kind.s === "account" || kind.s === "key")) return true;
  return field(value, "seq")?.t === "int" && field(value, "name")?.t === "text";
}

export function readFrame(buf: Uint8Array, at: number, salt?: Uint8Array): { ok: true; value: Value; next: number } | { ok: false } | null {
  if (buf.length - at < 8) return null;
  const length = u32at(buf, at);
  if (buf.length - at < 8 + length) return null;
  const crc = u32at(buf, at + 4 + length);
  if (crc32(buf.subarray(at, at + 4 + length), salt) !== crc) return { ok: false };
  try {
    const value = decode(buf.subarray(at + 4, at + 4 + length));
    if (!logValue(value)) return { ok: false };
    return { ok: true, value, next: at + 8 + length };
  } catch {
    return { ok: false };
  }
}

export function saltOf(root: Value): Uint8Array | undefined {
  const salt = field(root, "salt");
  return salt?.t === "text" && salt.s.length > 0 ? new Uint8Array(Buffer.from(salt.s, "hex")) : undefined;
}

export function laterFrame(buf: Uint8Array, from: number, salt?: Uint8Array): boolean {
  for (let j = from; j + 8 <= buf.length; j++) {
    const found = readFrame(buf, j, salt);
    if (found?.ok) return true;
  }
  return false;
}

// A person who came after the log was last written whole. It is one frame, so a visitor costs one append.
export function accountFrame(key: string, id: Value, next: number, salt: Uint8Array | null): Uint8Array {
  return frame(encode(rec({ k: vtext("account"), token: vtext(key), id, next: vint(next) })), salt);
}

export function isAccount(value: Value): boolean {
  const kind = field(value, "k");
  return kind?.t === "text" && kind.s === "account";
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
  const loaded = values.filter((value) => !isHeader(value) && !isAccount(value)).length;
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
  let salt: Uint8Array | undefined;
  while (at < buf.length) {
    const found = readFrame(buf, at, values.length > 0 ? salt : undefined);
    if (found?.ok) {
      if (found.next <= at) throw new Error(`unreadable log record at byte ${at}`);
      if (values.length === 0) salt = saltOf(found.value);
      values.push(found.value);
      at = found.next;
      continue;
    }
    if (laterFrame(buf, at + 1, salt)) throw new Error(`unreadable log record at byte ${at}`);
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
    next: vint(event.next),
    ...(event.call ? { call: vtext(event.call) } : {}),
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
    next: field(value, "next")?.t === "int" ? Number(intOf(value, "next")) : -1,
    call: textOf(value, "call"),
  };
}

export function readHeader(root: Value): SchemaHeader {
  const list = field(root, "header");
  const records = list?.t === "list"
    ? list.xs.map((item) => {
      const fields = field(item, "fields");
      return {
        name: textOf(item, "name"),
        version: Number(intOf(item, "version")),
        hash: textOf(item, "hash"),
        ...(fields?.t === "list" ? { fields: fields.xs.flatMap((f) => (f.t === "text" ? [f.s] : [])) } : {}),
      };
    })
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
      xs: snapshot.pending.map((job) => rec({ name: vtext(job.name), args: { t: "list", xs: job.args }, at: vint(job.at), owner: vtext(job.owner ?? "") })),
    },
    gates: { t: "list", xs: snapshot.gateKeys.map((key) => vtext(key)) },
    crossings: { t: "list", xs: snapshot.crossings.map(crossingValue) },
    hashes: { t: "list", xs: snapshot.hashes.map((item) => rec({ key: vtext(item.key), hash: vtext(item.hash) })) },
    deliveries: {
      t: "list",
      xs: snapshot.deliveries.map((item) => rec({ key: vtext(item.key), subjects: { t: "list", xs: item.subjects.map((subject) => vtext(subject)) } })),
    },
    calls: { t: "list", xs: snapshot.calls.map((key) => vtext(key)) },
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
          ...(textOf(job, "owner") ? { owner: textOf(job, "owner") } : {}),
        }))
      : [],
    gateKeys: gates?.t === "list" ? gates.xs.flatMap((item) => (item.t === "text" ? [item.s] : [])) : [],
    crossings: crossingList(field(value, "crossings")),
    hashes: pairList(field(value, "hashes"), "hash"),
    deliveries: deliveryList(field(value, "deliveries")),
    calls: (() => {
      const calls = field(value, "calls");
      return calls?.t === "list" ? calls.xs.flatMap((item) => (item.t === "text" ? [item.s] : [])) : [];
    })(),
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
    hash: vtext(job.hash),
    kind: vtext(job.kind),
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
    hash: textOf(job, "hash"),
    kind: textOf(job, "kind") === "forget" ? "forget" : "",
  }));
}

// The hash of the arguments of a crossing, which tells two messages with one key apart. A `personal` value
// enters it as `seal` gives it, which the world makes with the key of its subject, so the hash cannot be read
// back to the value, and after `forget` deletes that key it cannot be matched to it either.
export function argsHash(args: Value[], seal?: (value: Value & { t: "personal" }) => Value): string {
  const canonical = (value: Value): Value => {
    if (value.t === "personal" && seal) return seal(value);
    return mapContainers(value, canonical) ?? value;
  };
  return createHash("sha256").update(encode({ t: "list", xs: args.map(canonical) })).digest("hex");
}

// The key a person's values are sealed with in a hash. It is one frame, kept until that person is forgotten.
export function keyFrame(subject: string, key: string, salt: Uint8Array | null): Uint8Array {
  return frame(encode(rec({ k: vtext("key"), subject: vtext(subject), key: vtext(key) })), salt);
}

export function isKeyFrame(value: Value): boolean {
  const kind = field(value, "k");
  return kind?.t === "text" && kind.s === "key";
}

export function conflictMark(key: string, hash: string): string {
  return `~${hash}:${key}`;
}

export function foreignDeliveries(events: Event[], saved: Delivery[]): Delivery[] {
  const found = [...saved];
  for (const event of events) {
    if (event.name !== "ack" || !event.gateKey.startsWith(CROSS)) continue;
    const key = carriedKey(event.gateKey);
    if (key.startsWith("f:") || key.startsWith("~")) continue;
    const subjects = event.args?.t === "list" ? event.args.xs.flatMap((item) => (item.t === "id" ? [idKey(item)] : [])) : [];
    found.push({ key, subjects });
  }
  return found;
}

function writtenId(item: Value): Value | null {
  if (item.t === "id") return item;
  if (item.t !== "rec") return null;
  const id = reveal(field(item, "id"));
  if (id && (id.t === "id" || id.t === "int" || id.t === "text")) return id;
  return null;
}

export function isRowPatch(value: Value): boolean {
  const kind = field(value, "k");
  return kind?.t === "text" && kind.s === "rows";
}

const withId = new WeakSet<Value>();
const idLists = new WeakSet<Value[]>();

function carriesId(row: Value): boolean {
  if (withId.has(row)) return true;
  if (!writtenId(row)) return false;
  withId.add(row);
  return true;
}

// How many rows two lists share at the start and at the end, as the same objects. A write copies
// the list and replaces, adds, or drops the rows it touches, so what lies between is the rows
// written. A row in that stretch that did not change is the same by value and makes no patch.
export function sharedEnds(prev: readonly Value[], next: readonly Value[]): { head: number; tail: number } {
  let head = 0;
  while (head < prev.length && head < next.length && prev[head] === next[head]) head++;
  let tail = 0;
  while (tail < prev.length - head && tail < next.length - head && prev[prev.length - 1 - tail] === next[next.length - 1 - tail]) tail++;
  return { head, tail };
}

export function rowPatch(before: Value, after: Value): Value | null {
  if (after.t !== "list" || (before.t !== "list" && before.t !== "none")) return null;
  const prev = before.t === "list" ? before.xs : [];
  const { head, tail } = sharedEnds(prev, after.xs);
  // The rows outside the stretch are the same objects in both lists. A list that came out of a
  // row patch was checked whole, so only a list met for the first time is checked again.
  if (!idLists.has(prev) && !prev.every(carriesId)) return null;
  const gone = prev.slice(head, prev.length - tail);
  const fresh = after.xs.slice(head, after.xs.length - tail);
  if (!fresh.every(carriesId)) return null;
  idLists.add(after.xs);
  const prevBy = new Map(gone.map((row) => [idKey(writtenId(row)!), row]));
  const nextBy = new Map(fresh.map((row) => [idKey(writtenId(row)!), row]));
  const patches: Value[] = [];
  for (const [key, row] of prevBy) {
    const updated = nextBy.get(key);
    const id = writtenId(row)!;
    if (!updated) patches.push(rec({ id, before: row, after: NONE }));
    else if (!equal(row, updated)) patches.push(rec({ id, before: row, after: updated }));
  }
  for (const [key, row] of nextBy) {
    if (!prevBy.has(key)) patches.push(rec({ id: writtenId(row)!, before: NONE, after: row }));
  }
  patches.sort((a, b) => {
    const ak = idKey(field(a, "id") ?? NONE);
    const bk = idKey(field(b, "id") ?? NONE);
    return ak < bk ? -1 : ak > bk ? 1 : 0;
  });
  return rec({ k: vtext("rows"), rows: { t: "list", xs: patches } });
}

// The rows of a collection while row patches are applied to it one after another, as a log is read.
// Each row is found by its id and a row that is dropped leaves a gap that `finish` closes, so a patch
// costs the rows it names and not the rows the collection holds. Applying one patch to a list at a
// time is linear in the list for every patch, and a log of n events was quadratic.
export class RowFold {
  private xs: (Value | undefined)[];
  private at = new Map<string, number>();
  // A list that holds two rows with one id cannot be followed by id, and is applied the long way.
  private twice = false;

  constructor(current: Value | undefined) {
    this.xs = current?.t === "list" ? [...current.xs] : [];
    this.xs.forEach((row, place) => this.note(row!, place));
  }

  private static keyOf(row: Value): string | undefined {
    const id = writtenId(row);
    if (id) return `${id.t}:${idKey(id)}`;
    return row.t === "int" || row.t === "text" ? `${row.t}:${idKey(row)}` : undefined;
  }

  private note(row: Value, place: number) {
    const key = RowFold.keyOf(row);
    if (key === undefined) return;
    if (this.at.has(key)) this.twice = true;
    else this.at.set(key, place);
  }

  apply(patch: Value): this {
    const rows = field(patch, "rows");
    if (rows?.t !== "list") return this;
    for (const item of rows.xs) {
      const id = field(item, "id") ?? NONE;
      const after = field(item, "after") ?? NONE;
      const key = `${id.t}:${idKey(id)}`;
      const place = this.twice ? this.scan(id) : (this.at.get(key) ?? -1);
      if (after.t === "none") {
        if (place >= 0) this.drop(place);
      } else if (place >= 0) {
        this.xs[place] = after;
        if (this.twice) continue;
        // A row put in another's place keeps the place under its own id.
        const now = RowFold.keyOf(after);
        if (now !== key) {
          this.at.delete(key);
          if (now !== undefined) {
            if (this.at.has(now)) this.twice = true;
            else this.at.set(now, place);
          }
        }
      } else {
        this.xs.push(after);
        this.note(after, this.xs.length - 1);
      }
    }
    return this;
  }

  private scan(id: Value): number {
    return this.xs.findIndex((row) => {
      if (!row) return false;
      const found = writtenId(row);
      return found ? equal(found, id) : equal(row, id);
    });
  }

  private drop(place: number) {
    const key = RowFold.keyOf(this.xs[place]!);
    if (this.twice) {
      this.xs.splice(place, 1);
      return;
    }
    this.xs[place] = undefined;
    if (key !== undefined) this.at.delete(key);
  }

  finish(): Value {
    return { t: "list", xs: this.xs.filter((row): row is Value => row !== undefined) };
  }
}

export function applyRowPatch(current: Value, patch: Value): Value {
  const rows = field(patch, "rows");
  if (rows?.t !== "list") return current.t === "list" ? current : { t: "list", xs: [] };
  return new RowFold(current).apply(patch).finish();
}

function pairList(value: Value | undefined, fieldName: string): { key: string; hash: string }[] {
  if (value?.t !== "list") return [];
  return value.xs.flatMap((item) => {
    const key = textOf(item, "key");
    const hash = textOf(item, fieldName);
    return key ? [{ key, hash }] : [];
  });
}

function deliveryList(value: Value | undefined): Delivery[] {
  if (value?.t !== "list") return [];
  return value.xs.flatMap((item) => {
    const key = textOf(item, "key");
    if (!key) return [];
    const subjects = field(item, "subjects");
    return [{ key, subjects: subjects?.t === "list" ? subjects.xs.flatMap((subject) => (subject.t === "text" ? [subject.s] : [])) : [] }];
  });
}

function settled(job: Crossing, done: Set<string>, hashes: Map<string, string>): boolean {
  if (job.kind === "forget") return done.has(job.key);
  const known = hashes.get(job.key);
  if (job.hash && known && known !== job.hash) return done.has(conflictMark(job.key, job.hash));
  return done.has(job.key);
}

export function foldCrossings(events: Event[], open: Crossing[], done: Set<string>, hashes: Map<string, string> = new Map()): Crossing[] {
  for (const job of open) if (job.hash && !hashes.has(job.key)) hashes.set(job.key, job.hash);
  let box = open.filter((job) => !settled(job, done, hashes));
  for (const event of events) {
    if (event.gateKey.startsWith(CROSS)) {
      done.add(carriedKey(event.gateKey));
      box = box.filter((job) => !settled(job, done, hashes));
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
      if ((kind === "after" || kind === "forget") && textOf(op, "key")) {
        const key = textOf(op, "key");
        const args = field(op, "args")?.t === "list" ? field(op, "args")!.xs : [];
        const hash = textOf(op, "hash") || argsHash(args);
        const known = hashes.get(key);
        if (known === undefined) hashes.set(key, hash);
        const job = crossingFrom(event, op, kind === "forget" ? 0 : ord);
        if (kind === "forget") {
          if (!done.has(key) && !box.some((item) => item.key === key)) box.push(job);
          continue;
        }
        const conflict = known !== undefined && known !== hash;
        if (conflict) {
          if (!done.has(conflictMark(key, hash)) && !box.some((item) => item.key === key && item.hash === hash)) box.push(job);
        } else if (!done.has(key) && !box.some((item) => item.intent === event.seq && item.key === key)) box.push(job);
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
    hash: textOf(op, "hash") || argsHash(field(op, "args")?.t === "list" ? field(op, "args")!.xs : []),
    kind: textOf(op, "op") === "forget" ? "forget" : "",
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

export function applySchedule(ops: Value[], pending: PendingJob[], owner?: string) {
  let open = pending;
  for (const op of ops) {
    const kind = textOf(op, "op");
    const name = textOf(op, "name");
    const args = field(op, "args")?.t === "list" ? field(op, "args")!.xs : [];
    if (kind === "after" && !textOf(op, "key")) open = [...open, { name, args, at: intOf(op, "at"), ...(owner ? { owner } : {}) }];
    if (kind === "stop") open = open.filter((job) => job.name !== name || !sameArgs(job.args, args));
  }
  return open;
}

export function replayPending(log: Event[], open: PendingJob[] = []): PendingJob[] {
  for (const event of log) {
    const ops = event.schedule?.t === "list" ? event.schedule.xs : [];
    open = applySchedule(ops, open, idKey(event.caller));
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
