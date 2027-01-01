// The bytes of a value (docs/spec/values.md), read and written in JavaScript: what a compiled screen needs to speak
// to a Skelpy server without the engine. A value is held as JavaScript holds it where the two are the same thing, and
// as a small object of its own where they are not, so a value read and written back is the same bytes.
//
//   none        null                 bool      true, false          text      a string
//   int         a number while it is a safe integer, and a BigInt past that: the compiled code reads the first only
//   list        an array             rec       an object, its type under TYPE when it has one
//   id, money, tag, held, some, ok, err, personal, forgotten, sealed: the classes of kinds.js
//   every other kind: a Raw of its kind byte and its bytes, carried and never read

import { TYPE, Id, Money, Tag, Held, Some, Ok, Err, Personal, Tuple, Entries, Raw, FORGOTTEN, SEALED } from './kinds.js'

const utf8 = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true })
const toUtf8 = new TextEncoder()
const HEX = Array.from({ length: 256 }, (_, n) => n.toString(16).padStart(2, '0'))
export const hex = (bytes) => {
  let out = ''
  for (const byte of bytes) out += HEX[byte]
  return out
}
export const unhex = (text) => {
  const out = new Uint8Array(text.length / 2)
  for (let at = 0; at < out.length; at++) out[at] = parseInt(text.substr(at * 2, 2), 16)
  return out
}
const SAFE = BigInt(Number.MAX_SAFE_INTEGER)
const int = (big) => (big <= SAFE && big >= -SAFE ? Number(big) : big)

// The scalar kinds that are carried as their bytes: how many bytes follow the kind byte, or a function that says.
const carried = {
  19: () => 8,
  20: () => 8,
  21: () => 8,
  22: () => 4,
  31: () => 4,
  18: () => 17,
  17: (view, at) => 1 + (view.getUint8(at) & 127),
  24: (view, at) => 4 + view.getUint32(at, true),
  32: (view, at) => 4 + view.getUint32(at, true),
  23: (view, at) => 12 + view.getUint32(at + 8, true),
}

export function decode(bytes) {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  let at = 0
  const u32 = () => {
    const n = view.getUint32(at, true)
    at += 4
    return n
  }
  const i64 = () => {
    const n = view.getBigInt64(at, true)
    at += 8
    return int(n)
  }
  const text = () => {
    const size = u32()
    at += size
    return utf8.decode(bytes.subarray(at - size, at))
  }
  const many = (count) => {
    const out = new Array(count)
    for (let n = 0; n < count; n++) out[n] = value()
    return out
  }
  const fields = () => {
    const out = {}
    for (let n = u32(); n > 0; n--) {
      const name = text()
      out[name] = value()
    }
    return out
  }
  function value() {
    const kind = bytes[at++]
    switch (kind) {
      case 0:
        return null
      case 1:
        return bytes[at++] === 1
      case 2:
        return i64()
      case 3:
        return text()
      case 4:
        at += 16
        return new Id(hex(bytes.subarray(at - 16, at)))
      case 5: {
        const amount = i64()
        return new Money(amount, text())
      }
      case 6:
        return many(u32())
      case 7:
        return fields()
      case 8:
        return new Tag(text())
      case 9:
        return new Some(value())
      case 10: {
        const who = value()
        return new Personal(who, value(), undefined)
      }
      case 11:
        return FORGOTTEN
      case 12: {
        const type = [text(), i64()]
        const out = fields()
        out[TYPE] = type
        return out
      }
      case 13:
        return SEALED
      case 15: {
        const until = i64()
        const who = value()
        return new Personal(who, value(), until)
      }
      case 25:
        return new Tuple(many(u32()))
      case 26: {
        const entries = []
        for (let n = u32(); n > 0; n--) entries.push([value(), value()])
        return new Entries(26, entries)
      }
      case 27:
        return new Entries(27, many(u32()).map((key) => [key]))
      case 28:
        return new Ok(value())
      case 29:
        return new Err(value())
      case 30: {
        const name = text()
        return new Held(name, many(u32()))
      }
      // A locked value: whose it is, then its sealed bytes; kept for a time, its day first.
      case 14:
      case 16: {
        const from = at
        if (kind === 16) at += 8
        value()
        at += 4 + view.getUint32(at, true)
        return new Raw(kind, bytes.slice(from, at))
      }
      default: {
        const size = carried[kind]
        if (!size) throw new Error(`no value starts with the byte ${kind}`)
        const from = at
        at += size(view, at)
        return new Raw(kind, bytes.slice(from, at))
      }
    }
  }
  const read = value()
  if (at !== bytes.length) throw new Error('bytes after the value')
  return read
}

export function encode(value) {
  let out = new Uint8Array(256)
  let view = new DataView(out.buffer)
  let at = 0
  const room = (more) => {
    if (at + more <= out.length) return
    const next = new Uint8Array(Math.max(out.length * 2, at + more))
    next.set(out)
    out = next
    view = new DataView(out.buffer)
  }
  const byte = (n) => {
    room(1)
    out[at++] = n
  }
  const u32 = (n) => {
    room(4)
    view.setUint32(at, n, true)
    at += 4
  }
  const i64 = (n) => {
    room(8)
    view.setBigInt64(at, BigInt(n), true)
    at += 8
  }
  const put = (bytes) => {
    room(bytes.length)
    out.set(bytes, at)
    at += bytes.length
  }
  const text = (s) => {
    const bytes = toUtf8.encode(s)
    u32(bytes.length)
    put(bytes)
  }
  const fields = (rec) => {
    const names = Object.keys(rec)
    u32(names.length)
    for (const name of names) {
      text(name)
      write(rec[name])
    }
  }
  function write(v) {
    if (v === null || v === undefined) return byte(0)
    switch (typeof v) {
      case 'boolean':
        byte(1)
        return byte(v ? 1 : 0)
      case 'number':
      case 'bigint':
        byte(2)
        return i64(v)
      case 'string':
        byte(3)
        return text(v)
    }
    if (Array.isArray(v)) {
      byte(6)
      u32(v.length)
      return v.forEach(write)
    }
    if (v instanceof Id) {
      byte(4)
      return put(unhex(v.hex))
    }
    if (v instanceof Money) {
      byte(5)
      i64(v.amount)
      return text(v.currency)
    }
    if (v instanceof Tag) {
      byte(8)
      return text(v.name)
    }
    if (v instanceof Some || v instanceof Ok || v instanceof Err) {
      byte(v instanceof Some ? 9 : v instanceof Ok ? 28 : 29)
      return write(v.value)
    }
    if (v instanceof Held) {
      byte(30)
      text(v.name)
      u32(v.values.length)
      return v.values.forEach(write)
    }
    if (v instanceof Personal) {
      byte(v.until === undefined ? 10 : 15)
      if (v.until !== undefined) i64(v.until)
      write(v.who)
      return write(v.value)
    }
    if (v === FORGOTTEN) return byte(11)
    if (v === SEALED) return byte(13)
    if (v instanceof Tuple) {
      byte(25)
      u32(v.values.length)
      return v.values.forEach(write)
    }
    if (v instanceof Entries) {
      byte(v.kind)
      u32(v.entries.length)
      return v.entries.forEach((entry) => entry.forEach(write))
    }
    if (v instanceof Raw) {
      byte(v.kind)
      return put(v.bytes)
    }
    if (v[TYPE]) {
      byte(12)
      text(v[TYPE][0])
      i64(v[TYPE][1])
    } else byte(7)
    fields(v)
  }
  write(value)
  return out.slice(0, at)
}
