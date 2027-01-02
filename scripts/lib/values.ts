// The bytes of a value (docs/spec/values.md), read and written for the scripts that speak to a server as a window
// does: a frame it is sent, read, and one it sends, written. A reader of its own, from the specification, as the
// runner of the conformance suite has its own.

export type Value =
  | { t: "none" }
  | { t: "bool"; v: boolean }
  | { t: "int"; n: bigint }
  | { t: "text"; s: string }
  | { t: "id"; b: Uint8Array }
  | { t: "money"; cents: bigint; cur: string }
  | { t: "list"; xs: Value[] }
  | { t: "rec"; f: [string, Value][]; type?: string; ver?: bigint }
  | { t: "tag"; name: string }
  | { t: "some"; v: Value }
  | { t: "personal"; subject: Value; v: Value; until?: bigint }
  | { t: "forgotten" }
  | { t: "sealed" }
  | { t: "locked"; subject: Value; sealed: Uint8Array; until?: bigint }
  | { t: "map"; entries: [Value, Value][] }
  | { t: "set"; xs: Value[] };

export const NONE: Value = { t: "none" };
export const vint = (n: number | bigint): Value => ({ t: "int", n: BigInt(n) });
export const vtext = (s: string): Value => ({ t: "text", s });
export const vbool = (v: boolean): Value => ({ t: "bool", v });

// A record of fields, in the order of their names, as the server writes the messages it reads.
export function rec(fields: Record<string, Value>): Value {
  return { t: "rec", f: Object.entries(fields).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)) };
}

// A field of a record, or nothing, so fields can be read in a chain.
export function field(value: Value | undefined, name: string): Value | undefined {
  return value?.t === "rec" ? value.f.find(([key]) => key === name)?.[1] : undefined;
}

const encoder = new TextEncoder();
// A byte order mark at the start of a text is part of it.
const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

export function encode(value: Value): Uint8Array {
  const out: number[] = [];
  const u32 = (n: number) => out.push(n & 0xff, (n >>> 8) & 0xff, (n >>> 16) & 0xff, (n >>> 24) & 0xff);
  const i64 = (n: bigint) => {
    let v = BigInt.asUintN(64, n);
    for (let i = 0; i < 8; i++) {
      out.push(Number(v & 0xffn));
      v >>= 8n;
    }
  };
  const text = (s: string) => {
    const bytes = encoder.encode(s);
    u32(bytes.length);
    out.push(...bytes);
  };
  const write = (v: Value): void => {
    switch (v.t) {
      case "none":
        return void out.push(0);
      case "bool":
        return void out.push(1, v.v ? 1 : 0);
      case "int":
        out.push(2);
        return i64(v.n);
      case "text":
        out.push(3);
        return text(v.s);
      case "id":
        return void out.push(4, ...v.b);
      case "money":
        out.push(5);
        i64(v.cents);
        return text(v.cur);
      case "list":
        out.push(6);
        u32(v.xs.length);
        return v.xs.forEach(write);
      case "rec":
        if (v.type !== undefined) {
          out.push(12);
          text(v.type);
          i64(v.ver ?? 1n);
        } else out.push(7);
        u32(v.f.length);
        for (const [name, item] of v.f) {
          text(name);
          write(item);
        }
        return;
      case "tag":
        out.push(8);
        return text(v.name);
      case "some":
        out.push(9);
        return write(v.v);
      case "personal":
        if (v.until !== undefined) {
          out.push(15);
          i64(v.until);
        } else out.push(10);
        write(v.subject);
        return write(v.v);
      case "forgotten":
        return void out.push(11);
      case "sealed":
        return void out.push(13);
      case "locked":
        if (v.until !== undefined) {
          out.push(16);
          i64(v.until);
        } else out.push(14);
        write(v.subject);
        u32(v.sealed.length);
        return void out.push(...v.sealed);
      case "map":
        out.push(26);
        u32(v.entries.length);
        return v.entries.forEach(([key, held]) => (write(key), write(held)));
      case "set":
        out.push(27);
        u32(v.xs.length);
        return v.xs.forEach(write);
    }
  };
  write(value);
  return Uint8Array.from(out);
}

// One value, which the bytes hold whole; a byte, a length, or a text that is not what the specification says is
// refused.
export function decode(bytes: Uint8Array): Value {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let at = 0;
  const need = (n: number) => {
    if (at + n > bytes.length) throw new Error("a value runs past its bytes");
  };
  const u32 = () => {
    need(4);
    const n = view.getUint32(at, true);
    at += 4;
    return n;
  };
  const i64 = () => {
    need(8);
    const n = view.getBigInt64(at, true);
    at += 8;
    return n;
  };
  const raw = (n: number) => {
    need(n);
    const out = bytes.slice(at, at + n);
    at += n;
    return out;
  };
  const text = () => decoder.decode(raw(u32()));
  const fields = () => {
    const out: [string, Value][] = [];
    for (let n = u32(); n > 0; n--) out.push([text(), read()]);
    return out;
  };
  const read = (): Value => {
    need(1);
    const kind = bytes[at++]!;
    switch (kind) {
      case 0:
        return NONE;
      case 1:
        return { t: "bool", v: raw(1)[0] === 1 };
      case 2:
        return { t: "int", n: i64() };
      case 3:
        return { t: "text", s: text() };
      case 4:
        return { t: "id", b: raw(16) };
      case 5: {
        const cents = i64();
        const cur = text();
        if (!/^[A-Z]{3}$/.test(cur)) throw new Error(`a currency that is not three capital letters: ${cur}`);
        return { t: "money", cents, cur };
      }
      case 6: {
        const xs: Value[] = [];
        for (let n = u32(); n > 0; n--) xs.push(read());
        return { t: "list", xs };
      }
      case 7:
        return { t: "rec", f: fields() };
      case 8:
        return { t: "tag", name: text() };
      case 9:
        return { t: "some", v: read() };
      case 10:
        return { t: "personal", subject: read(), v: read() };
      case 11:
        return { t: "forgotten" };
      case 12: {
        const type = text();
        const ver = i64();
        return { t: "rec", type, ver, f: fields() };
      }
      case 13:
        return { t: "sealed" };
      case 14:
        return { t: "locked", subject: read(), sealed: raw(u32()) };
      case 15: {
        const until = i64();
        return { t: "personal", until, subject: read(), v: read() };
      }
      case 16: {
        const until = i64();
        return { t: "locked", until, subject: read(), sealed: raw(u32()) };
      }
      case 26: {
        const entries: [Value, Value][] = [];
        for (let n = u32(); n > 0; n--) entries.push([read(), read()]);
        return { t: "map", entries };
      }
      case 27: {
        const xs: Value[] = [];
        for (let n = u32(); n > 0; n--) xs.push(read());
        return { t: "set", xs };
      }
      default:
        throw new Error(`a kind of value that is not one: ${kind}`);
    }
  };
  const value = read();
  if (at !== bytes.length) throw new Error("bytes left after a value");
  return value;
}
