// What a compiled screen computes itself: the operations whose result in JavaScript is, by construction, the one the
// engine gives (crates/skelpy-core/src/eval/). Each reads the kinds it is sure of and nothing else: given any other
// value, or a number that leaves the integers JavaScript holds exactly, it does not guess. It stops with `Engine`,
// which says the screen needs the engine for this, and the page loads it. The rule is that a wrong answer is never
// given: a slow right one is.
import { Entries, FORGOTTEN, Id, Money, Personal, Some, Tag, Tuple } from './kinds.js'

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
// A zero is the zero: JavaScript has one with a sign, which a product by nothing gives, and the engine has none.
const safe = (n, op) => (Number.isSafeInteger(n) ? n + 0 : bail(`${op} past 2^53`))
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
// A whole number divided by another as the engine divides (i64::checked_div, checked_rem): toward zero, and what is
// left over has the sign of what was divided. By zero the engine stops, so it is the engine's. What is left over of
// two safe integers is exact in JavaScript, and what remains divides with nothing left, which is exact too.
export const rem = (a, b) => (int(a) && int(b) && b !== 0 ? (a % b) + 0 : bail('% of these kinds'))
export const div = (a, b) => (int(a) && int(b) && b !== 0 ? (a - (a % b)) / b + 0 : bail('/ of these kinds'))
// The whole numbers from one to another, which is left out; none when the second is not past the first. A range of
// more than a million is the engine's, which counts what it costs.
const RANGE_MOST = 1 << 20
export const range = (from, to) => {
  if (!int(from) || !int(to)) return bail('a range of these kinds')
  if (to - from > RANGE_MOST) return bail('a range of more than a million numbers')
  const out = []
  for (let n = from; n < to; n++) out.push(n)
  return out
}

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
// How many values a list, a set or a map holds.
export const length = (v) => (Array.isArray(v) ? v.length : v instanceof Entries ? v.entries.length : bail('the length of this kind'))
// Each value of a list given to a function, in its order. A value of a person among them is the engine's to give.
export const map = (v, by) => {
  const items = list(v)
  const out = new Array(items.length)
  for (let at = 0; at < items.length; at++) {
    if (items[at] instanceof Personal) return bail('a list that holds the values of persons')
    out[at] = by(items[at])
  }
  return out
}
// A place of a tuple (Op::Place): of the tuple an Option holds, of a person's, none of none, what was forgotten of
// what was, and a person's value at the place as the value it is.
export const place = (v, at) => {
  if (v instanceof Some) v = v.value
  if (v instanceof Personal) v = v.value
  if (v === null) return null
  if (v === FORGOTTEN) return FORGOTTEN
  if (v instanceof Tuple && at < v.values.length) {
    const held = v.values[at]
    return held instanceof Personal ? held.value : held
  }
  return bail(`the place ${at} of what is no tuple`)
}

// A key of a set or a map, of the kinds whose order in the engine (value/key.rs, `compare`) makes two the same key
// exactly when they are the same value: a whole number, true or false, and a tuple of these. Two keys of these kinds
// are the same when their texts here are. A key of another kind is never the same as one of these, and is not told
// apart from another of its own kind here: a text is ordered by rules JavaScript does not hold.
const keyText = (v) => {
  switch (typeof v) {
    case 'number':
    case 'bigint':
      return `i${v}`
    case 'boolean':
      return v ? 'b1' : 'b0'
  }
  if (!(v instanceof Tuple)) return undefined
  let out = '('
  for (const one of v.values) {
    const text = keyText(one)
    if (text === undefined) return undefined
    out += `${text},`
  }
  return `${out})`
}
// The keys of a set or a map that arrived, read once: what holds them is never changed in place.
const keysOf = new WeakMap()
const keys = (held) => {
  let known = keysOf.get(held)
  if (!known) {
    known = new Set()
    for (const [key] of held.entries) {
      const text = keyText(key)
      if (text !== undefined) known.add(text)
    }
    keysOf.set(held, known)
  }
  return known
}
// Whether a set holds a value, or a map a key (eval/data.rs, `found`): a person's value is asked as the value it is,
// and what was forgotten is in none. What is no key stops the engine, and a key of another kind is the engine's.
export const has = (held, item) => {
  if (!(held instanceof Entries)) return bail('has of what is no set and no map')
  if (item instanceof Personal) item = item.value
  if (item === FORGOTTEN) return false
  const text = keyText(item)
  return text === undefined ? bail('has of a key of this kind') : keys(held).has(text)
}
// Whether a text holds another (Op::Contains, which is `str::contains`): texts that are well formed hold each
// other by their units of UTF-16 exactly where they do by their bytes of UTF-8. One that is not well formed, which
// only a person's typing gives, reaches the engine changed, so it is the engine's.
export const contains = (whole, part) =>
  typeof whole === 'string' && typeof part === 'string' && whole.isWellFormed() && part.isWellFormed() ? whole.includes(part) : bail('contains of these kinds')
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

// The key of a row, which tells it from the others of its list: what the key shows, and a tuple by what its values
// show. No page shows it.
export const keyed = (v) => (v instanceof Tuple ? `(${v.values.map(keyed).join(', ')})` : shown(v))

// A value as a page shows it (write_shown): a text as it is, none as nothing, and `some` as what it holds.
export const S = (v) => (typeof v === 'string' ? v : typeof v === 'number' ? String(v) : v === null ? '' : v instanceof Some ? S(v.value) : shown(v))

// A value in a hole of a text (show_after): what was forgotten shows nothing.
export const H = (v) => (typeof v === 'string' ? v : v === FORGOTTEN ? '' : shown(v))
