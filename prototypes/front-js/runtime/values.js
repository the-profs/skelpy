// What a compiled screen computes itself: the operations whose result in JavaScript is, by construction, the one the
// engine gives (crates/skelpy-core/src/eval/). Each reads the kinds it is sure of and nothing else: given any other
// value, or a number that leaves the integers JavaScript holds exactly, it does not guess. It stops with `Engine`,
// which says the screen needs the engine for this, and the page loads it. The rule is that a wrong answer is never
// given: a slow right one is.
import { FORGOTTEN, Id, Money, Personal, Some, Tag } from './kinds.js'

export class Engine extends Error {
  constructor(why) {
    super(`this needs the engine: ${why}`)
    this.why = why
  }
}
export const bail = (why) => {
  throw new Engine(why)
}

const int = (v) => typeof v === 'number'
const safe = (n, op) => (Number.isSafeInteger(n) ? n : bail(`${op} past 2^53`))
// A text the engine may hold is 16 MiB of UTF-8 at most (TEXT_BYTES_MOST), where it stops: one that could be longer,
// counted as three bytes for each unit of UTF-16, is the engine's to make or to refuse.
const LONGEST = Math.floor((16 << 20) / 3)
export const made = (text) => (text.length <= LONGEST ? text : bail('a text near the longest a text may be'))

// Whole numbers, while both are and the result stays one that JavaScript holds exactly: the engine's are of 64 bits.
export const add = (a, b) => (int(a) && int(b) ? safe(a + b, '+') : typeof a === 'string' && typeof b === 'string' ? made(a + b) : bail('+ of these kinds'))
export const sub = (a, b) => (int(a) && int(b) ? safe(a - b, '-') : bail('- of these kinds'))
// A product is exact when it is a safe integer: two safe integers whose product is one have no rounding on the way.
export const mul = (a, b) => (int(a) && int(b) ? safe(a * b, '*') : bail('* of these kinds'))
export const neg = (a) => (int(a) ? -a || 0 : bail('- of this kind'))

// True and false, and nothing else: a value that was forgotten is neither, and the engine says what it is then.
export const B = (v) => (v === true ? true : v === false ? false : bail('a condition that is no Bool'))
export const not = (v) => !B(v)

// Two values of one kind that JavaScript compares as the engine does: whole numbers, texts, by their units of UTF-16,
// which is the order of the specification (docs/spec/values.md), and true and false.
const plain = (a, b) => {
  const kind = typeof a
  return kind === typeof b && (kind === 'number' || kind === 'string' || kind === 'boolean')
}
export const eq = (a, b) => {
  if (plain(a, b)) return a === b
  if (a === null && b === null) return true
  if (a instanceof Id && b instanceof Id) return a.hex === b.hex
  if (a instanceof Tag && b instanceof Tag) return a.name === b.name
  if (a instanceof Some && b instanceof Some) return eq(a.value, b.value)
  // None beside a `some` is another value; beside anything else the engine says.
  if ((a === null && b instanceof Some) || (b === null && a instanceof Some)) return false
  return bail('== of these kinds')
}
export const ne = (a, b) => !eq(a, b)
const ordered = (a, b) => (plain(a, b) && typeof a !== 'boolean' ? true : bail('an order of these kinds'))
export const lt = (a, b) => ordered(a, b) && a < b
export const le = (a, b) => ordered(a, b) && a <= b
export const gt = (a, b) => ordered(a, b) && a > b
export const ge = (a, b) => ordered(a, b) && a >= b

// A list the screen holds, and how many rows it has.
export const list = (v) => (Array.isArray(v) ? v : bail('what is no list'))
export const count = (v) => list(v).length
// A field of a record, and of the record an Option holds (crates/skelpy-core/src/eval/read.rs, `found`): none of
// none, what was forgotten of what was, and a person's value as the value it is, which is how the engine reads one.
export const field = (v, name) => {
  if (v instanceof Some) v = v.value
  if (v === null) return null
  if (v === FORGOTTEN) return FORGOTTEN
  if (typeof v === 'object' && v.constructor === Object && Object.hasOwn(v, name)) {
    const held = v[name]
    return held instanceof Personal ? held.value : held
  }
  return bail(`the field ${name} of what is no record`)
}

// The name of a tag as a text shows it: a tag of a module, `orders.Paid`, is shown as its own name.
const own = (name) => name.slice(name.lastIndexOf('.') + 1)
// How many digits an amount has after the point, as ISO 4217 says (Currency::digits).
const NONE = 'BIF CLP DJF GNF ISK JPY KMF KRW PYG RWF UGX UYI VND VUV XAF XOF XPF'
const THREE = 'BHD IQD JOD KWD LYD OMR TND'
const FOUR = 'CLF UYW'
const digits = (currency) => (NONE.includes(currency) ? 0 : THREE.includes(currency) ? 3 : FOUR.includes(currency) ? 4 : 2)
function money({ amount, currency }) {
  if (!int(amount)) return bail('an amount past 2^53')
  const places = digits(currency)
  const abs = Math.abs(amount)
  const unit = 10 ** places
  const size = places ? `${Math.floor(abs / unit)}.${String(abs % unit).padStart(places, '0')}` : String(abs)
  return `${amount < 0 ? '-' : ''}${currency} ${size}`
}

// A value as a program shows it in a text (Value::show), of the kinds a screen shows.
export function shown(v) {
  switch (typeof v) {
    case 'string':
      return v
    case 'number':
    case 'bigint':
      return String(v)
    case 'boolean':
      return v ? 'true' : 'false'
  }
  if (v === null) return 'none'
  if (v === FORGOTTEN) return 'forgotten'
  if (v instanceof Id) return v.hex
  if (v instanceof Tag) return own(v.name)
  if (v instanceof Money) return money(v)
  if (v instanceof Personal) return shown(v.value)
  if (v instanceof Some) return `some(${shown(v.value)})`
  return bail('a text of this kind')
}

// A value as a page shows it (write_shown): a text as it is, none as nothing, and `some` as what it holds.
export const S = (v) => (typeof v === 'string' ? v : typeof v === 'number' ? String(v) : v === null ? '' : v instanceof Some ? S(v.value) : shown(v))

// A value in a hole of a text (show_after): what was forgotten shows nothing.
export const H = (v) => (typeof v === 'string' ? v : v === FORGOTTEN ? '' : shown(v))
