// A value of a file of bytes, printed as JSON with the kind of what JSON has no word for.
import { readFileSync } from 'node:fs'
import { decode, hex } from '../runtime/codec.js'
import { Id, Money, Tag, Held, Some, Ok, Err, Personal, Tuple, Entries, Raw, FORGOTTEN, SEALED } from '../runtime/kinds.js'

export function plain(v) {
  if (v === null || typeof v !== 'object') return typeof v === 'bigint' ? { $int: String(v) } : v
  if (Array.isArray(v)) return v.map(plain)
  if (v instanceof Id) return { $id: v.hex }
  if (v instanceof Money) return { $money: [plain(v.amount), v.currency] }
  if (v instanceof Tag) return { $tag: v.name }
  if (v instanceof Held) return { $held: v.name, values: v.values.map(plain) }
  if (v instanceof Some) return { $some: plain(v.value) }
  if (v instanceof Ok) return { $ok: plain(v.value) }
  if (v instanceof Err) return { $err: plain(v.value) }
  if (v instanceof Personal) return { $personal: plain(v.value), who: plain(v.who) }
  if (v instanceof Tuple) return { $tuple: v.values.map(plain) }
  if (v instanceof Entries) return { $entries: v.kind, entries: v.entries.map((entry) => entry.map(plain)) }
  if (v instanceof Raw) return { $raw: v.kind, bytes: hex(v.bytes) }
  if (v === FORGOTTEN) return { $forgotten: true }
  if (v === SEALED) return { $sealed: true }
  return Object.fromEntries(Object.entries(v).map(([name, value]) => [name, plain(value)]))
}

if (import.meta.url === `file://${process.argv[1]}`) {
  console.log(JSON.stringify(plain(decode(new Uint8Array(readFileSync(process.argv[2])))), null, 1))
}
