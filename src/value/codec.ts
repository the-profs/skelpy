import { fitsInt, vint, vtext, vbool, NONE, type Value } from "./value.ts";

const T_NONE = 0;
const T_BOOL = 1;
const T_INT = 2;
const T_TEXT = 3;
const T_ID = 4;
const T_MONEY = 5;
const T_LIST = 6;
const T_REC = 7;
const T_TAG = 8;
const T_SOME = 9;
const T_PERSONAL = 10;
const T_FORGOTTEN = 11;
const T_TYPED = 12;
const T_SEALED = 13;
const T_LOCKED = 14;
// A person's value that the program keeps for a time, and the end of the day it is cleared after.
const T_PERSONAL_UNTIL = 15;
const T_LOCKED_UNTIL = 16;

// Bytes that this module allocates itself, and so never a view of a shared buffer, which a socket or a response takes.
export type Bytes = Uint8Array<ArrayBuffer>;

let reuse: Map<Value, Bytes> | null = null;

export function sharingEncode<T>(body: () => T): T {
  const prev = reuse;
  reuse = new Map();
  try {
    return body();
  } finally {
    reuse = prev;
  }
}

export function encode(v: Value): Bytes {
  const hit = reuse?.get(v);
  if (hit) return hit;
  const parts: Uint8Array[] = [];
  write(v, parts);
  const cached = reuse?.get(v);
  if (cached) return cached;
  return concat(parts);
}

export function decode(buf: Uint8Array): Value {
  const r = { buf, i: 0 };
  const value = read(r);
  if (r.i !== buf.length) throw new Error("invalid frame");
  return value;
}

export function decodeFrames(buf: Uint8Array): { values: Value[]; end: number } {
  const r = { buf, i: 0 };
  const values: Value[] = [];
  while (r.i < buf.length) {
    const start = r.i;
    try {
      values.push(read(r));
    } catch {
      return { values, end: start };
    }
    if (r.i <= start) return { values, end: start };
  }
  return { values, end: r.i };
}

function concat(parts: Uint8Array[]): Bytes {
  const len = parts.reduce((n, p) => n + p.length, 0);
  const out = new Uint8Array(len);
  let o = 0;
  for (const p of parts) {
    out.set(p, o);
    o += p.length;
  }
  return out;
}

function write(v: Value, parts: Uint8Array[]) {
  if (reuse && (v.t === "rec" || v.t === "list")) {
    const hit = reuse.get(v);
    if (hit) {
      parts.push(hit);
      return;
    }
    const nested: Uint8Array[] = [];
    writeOne(v, nested);
    const bytes = concat(nested);
    reuse.set(v, bytes);
    parts.push(bytes);
    return;
  }
  writeOne(v, parts);
}

function writeOne(v: Value, parts: Uint8Array[]) {
  switch (v.t) {
    case "none":
      parts.push(new Uint8Array([T_NONE]));
      return;
    case "bool":
      parts.push(new Uint8Array([T_BOOL, v.v ? 1 : 0]));
      return;
    case "int":
      parts.push(new Uint8Array([T_INT]));
      parts.push(i64(v.n));
      return;
    case "text":
      parts.push(new Uint8Array([T_TEXT]));
      parts.push(text(v.s));
      return;
    case "id":
      parts.push(new Uint8Array([T_ID]));
      parts.push(v.b);
      return;
    case "money":
      parts.push(new Uint8Array([T_MONEY]));
      parts.push(i64(v.cents));
      parts.push(text(v.cur));
      return;
    case "list":
      parts.push(new Uint8Array([T_LIST]));
      parts.push(u32(v.xs.length));
      for (const x of v.xs) write(x, parts);
      return;
    case "rec":
      if (v.type) {
        parts.push(new Uint8Array([T_TYPED]));
        parts.push(text(v.type));
        parts.push(i64(BigInt(v.ver ?? 1)));
      } else parts.push(new Uint8Array([T_REC]));
      parts.push(u32(v.f.length));
      for (const [k, val] of v.f) {
        parts.push(text(k));
        write(val, parts);
      }
      return;
    case "personal":
      parts.push(new Uint8Array([v.until === undefined ? T_PERSONAL : T_PERSONAL_UNTIL]));
      if (v.until !== undefined) parts.push(i64(v.until));
      write(v.subject, parts);
      write(v.v, parts);
      return;
    case "forgotten":
      parts.push(new Uint8Array([T_FORGOTTEN]));
      return;
    case "sealed":
      parts.push(new Uint8Array([T_SEALED]));
      return;
    case "locked":
      parts.push(new Uint8Array([v.until === undefined ? T_LOCKED : T_LOCKED_UNTIL]));
      if (v.until !== undefined) parts.push(i64(v.until));
      write(v.subject, parts);
      parts.push(u32(v.box.length));
      parts.push(v.box);
      return;
    case "tag":
      parts.push(new Uint8Array([T_TAG]));
      parts.push(text(v.name));
      return;
    case "some":
      parts.push(new Uint8Array([T_SOME]));
      write(v.v, parts);
      return;
  }
}

function read(r: { buf: Uint8Array; i: number }): Value {
  const tag = u8(r);
  switch (tag) {
    case T_NONE:
      return NONE;
    case T_BOOL:
      return vbool(u8(r) === 1);
    case T_INT:
      return vint(readI64(r));
    case T_TEXT:
      return vtext(readText(r));
    case T_ID: {
      need(r, 16);
      const b = r.buf.slice(r.i, r.i + 16);
      r.i += 16;
      return { t: "id", b };
    }
    case T_MONEY: {
      const cents = readI64(r);
      const cur = readText(r);
      if (!/^[A-Z]{3}$/.test(cur)) throw new Error(`a currency that is not three capital letters, ${cur}`);
      return { t: "money", cents, cur };
    }
    case T_LIST: {
      const n = readU32(r);
      declared(r, n);
      const xs: Value[] = [];
      for (let i = 0; i < n; i++) xs.push(read(r));
      return { t: "list", xs };
    }
    case T_REC:
      return { t: "rec", f: readFields(r) };
    case T_TYPED: {
      const type = readText(r);
      const ver = Number(readI64(r));
      return { t: "rec", type, ver, f: readFields(r) };
    }
    case T_PERSONAL:
      return { t: "personal", subject: read(r), v: read(r) };
    case T_PERSONAL_UNTIL: {
      const until = readI64(r);
      return { t: "personal", subject: read(r), v: read(r), until };
    }
    case T_FORGOTTEN:
      return { t: "forgotten" };
    case T_SEALED:
      return { t: "sealed" };
    case T_LOCKED:
    case T_LOCKED_UNTIL: {
      const until = tag === T_LOCKED_UNTIL ? readI64(r) : undefined;
      const subject = read(r);
      const n = readU32(r);
      need(r, n);
      const box = r.buf.slice(r.i, r.i + n);
      r.i += n;
      return { t: "locked", subject, box, ...(until !== undefined ? { until } : {}) };
    }
    case T_TAG:
      return { t: "tag", name: readText(r) };
    case T_SOME:
      return { t: "some", v: read(r) };
    default:
      throw new Error(`bad tag ${tag}`);
  }
}

function u8(r: { buf: Uint8Array; i: number }): number {
  const n = r.buf[r.i];
  if (n === undefined) throw new Error("truncated");
  r.i++;
  return n;
}

function need(r: { buf: Uint8Array; i: number }, n: number) {
  if (n < 0 || r.i + n > r.buf.length) throw new Error("truncated");
}

// A log of thousands of events is decoded when it opens, so a number is read from the bytes as they are, and not
// through a view made for each one.
function readU32(r: { buf: Uint8Array; i: number }): number {
  need(r, 4);
  const b = r.buf;
  const i = r.i;
  r.i += 4;
  return (b[i]! | (b[i + 1]! << 8) | (b[i + 2]! << 16)) + b[i + 3]! * 0x1000000;
}

function readI64(r: { buf: Uint8Array; i: number }): bigint {
  need(r, 8);
  const low = readU32(r);
  const high = readU32(r);
  return BigInt.asIntN(64, (BigInt(high) << 32n) | BigInt(low));
}

function declared(r: { buf: Uint8Array; i: number }, n: number) {
  if (n > r.buf.length - r.i) throw new Error("length exceeds the remaining bytes");
}

function readFields(r: { buf: Uint8Array; i: number }): [string, Value][] {
  const n = readU32(r);
  declared(r, n);
  const f: [string, Value][] = [];
  for (let i = 0; i < n; i++) f.push([readText(r), read(r)]);
  return f;
}

function readText(r: { buf: Uint8Array; i: number }): string {
  const n = readU32(r);
  declared(r, n);
  const b = r.buf;
  const start = r.i;
  r.i += n;
  // Most texts of a log are short and plain, such as the names of fields, and are read without a decoder.
  if (n <= 64) {
    let i = start;
    while (i < start + n && b[i]! < 0x80) i++;
    if (i === start + n) return String.fromCharCode.apply(null, b.subarray(start, start + n) as unknown as number[]);
  }
  return TEXT.decode(b.subarray(start, start + n));
}

// A text that starts with a byte order mark keeps it: the decoder would drop it otherwise. Bytes that are not UTF-8
// are refused, as any bytes that are not a value are (docs/spec/values.md), and not read as a text they are not.
const TEXT = new TextDecoder("utf-8", { ignoreBOM: true, fatal: true });

function u32(n: number): Uint8Array {
  const b = new Uint8Array(4);
  new DataView(b.buffer).setUint32(0, n, true);
  return b;
}

// Every path that makes a number checks its range, so this never wraps one: it would rather stop.
function i64(n: bigint): Uint8Array {
  if (!fitsInt(n)) throw new Error(`${n} is outside 64 bits and is not written`);
  const b = new Uint8Array(8);
  new DataView(b.buffer).setBigInt64(0, n, true);
  return b;
}

function text(s: string): Uint8Array {
  const body = new TextEncoder().encode(s);
  const out = new Uint8Array(4 + body.length);
  out.set(u32(body.length), 0);
  out.set(body, 4);
  return out;
}
