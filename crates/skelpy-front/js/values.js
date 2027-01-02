// What compiled code computes itself: the operations whose result in JavaScript is, by construction, the one the
// evaluator gives (crates/skelpy-core/src/eval/). Each reads the kinds it is sure of and nothing else. Given any
// other value, or a number that leaves the whole numbers JavaScript holds exactly, it does not guess: it stops with
// `Engine`, and the expression is the evaluator's to work out. A wrong answer is never given: a slow right one is.
import { Entries, FORGOTTEN, Held, Id, Money, Personal, SEALED, Some, Tag, Tuple, isRec } from './kinds.js'

// `halts` is of a stop the engine is not asked about: what is read is not there yet, which it would not find either,
// or the engine itself is on its way, where it is what does again what waits for it (`coming`, in front.js).
export class Engine extends Error {
  constructor(why, halts) {
    super(why)
    this.halts = halts
  }
}
export const bail = (why, halts) => {
  throw new Engine(why, halts)
}

// The steps of what is worked out at one time (docs/reference.md, "Steps"). The evaluator counts them, and stops
// what takes more than it may. Compiled code counts no fewer than the evaluator would, at each function it enters
// and for what each operation reads, so what would stop there is given to the evaluator here, which says so. What the
// engine takes is counted apart, as the evaluator counts it: what compiled code counted too much of stops nothing.
export const STEPS = 10_000_000
let left = STEPS
let engines = STEPS
// A paint, or a call by itself, begins.
export const begin = () => {
  left = engines = STEPS
}
// How many steps the engine has left, once it took these.
export const rest = (spent) => (engines -= spent)
// How many steps were counted since.
export const counted = () => STEPS - left
export const cost = (steps) => {
  if ((left -= steps) < 0) bail('more steps than what is worked out at one time may take')
}

// A value that may not be there yet.
export const there = (held) => (held !== undefined ? held : bail('what is not there yet', true))
// A name of the program, which what a function is given first holds (Op::Name). One that nothing gives stops the
// evaluator.
export const N = (e, name) => there(e[name])

const int = (v) => typeof v === 'number'
// A zero is the zero: JavaScript has one with a sign, which a product by nothing gives, and the evaluator has none.
const safe = (n) => (Number.isSafeInteger(n) ? n + 0 : bail('a whole number past 2^53'))
// A text the evaluator may hold is 16 MiB of UTF-8 at most (TEXT_BYTES_MOST), where it stops: one that could be
// longer, counted as three bytes for each unit of UTF-16, is the evaluator's to make or to refuse. Its steps are one
// for each 64 bytes, and for each 16 of what is written out into it, which a unit in four is no fewer than.
const LONGEST = Math.floor((16 << 20) / 3)
export const made = (text) =>
  text.length <= LONGEST ? (cost(text.length >> 2), text) : bail('a text near the longest a text may be')

// Whole numbers, while both are and the result stays one that JavaScript holds exactly: the evaluator's are of 64
// bits.
export const add = (a, b) => (int(a) && int(b) ? safe(a + b) : bail('+ of these kinds'))
export const sub = (a, b) => (int(a) && int(b) ? safe(a - b) : bail('- of these kinds'))
// A product is exact when it is a safe integer: two safe integers whose product is one have no rounding on the way.
export const mul = (a, b) => (int(a) && int(b) ? safe(a * b) : bail('* of these kinds'))
export const neg = (a) => (int(a) ? -a || 0 : bail('- of this kind'))
// A whole number divided by another as the evaluator divides (i64::checked_div, checked_rem): toward zero, and what
// is left over has the sign of what was divided. By zero the evaluator stops, so it is the evaluator's. What is left
// over of two safe integers is exact in JavaScript, and what remains divides with nothing left, which is exact too.
export const rem = (a, b) => (int(a) && int(b) && b !== 0 ? (a % b) + 0 : bail('% of these kinds'))
export const div = (a, b) => (int(a) && int(b) && b !== 0 ? (a - (a % b)) / b + 0 : bail('/ of these kinds'))
// Two texts, one after the other.
export const cat = (a, b) => (typeof a === 'string' && typeof b === 'string' ? made(a + b) : bail('+ of these kinds'))
// The whole numbers from one to another, which is left out; none when the second is not past the first. A range of
// more than a million is the evaluator's.
const RANGE_MOST = 1 << 20
export const range = (from, to) => {
  if (!int(from) || !int(to)) return bail('a range of these kinds')
  if (to - from > RANGE_MOST) return bail('a range of more than a million numbers')
  const out = []
  for (let n = from; n < to; n++) out.push(n)
  cost(out.length)
  return out
}

// What a function gives of each value of a list, in a list (eval/build/chain.rs, a `map` that nothing follows). Each
// turn counts the steps of the function, the first too, which the evaluator counts with what is around the loop.
export const map = (list, per, by) => {
  if (!Array.isArray(list)) return bail('a map of what is no list')
  const out = []
  for (const item of list) {
    cost(per)
    out.push(by(item))
  }
  return out
}
// The same of the whole numbers from one to another, of which the evaluator makes no list either (Rows::Numbers): as
// many as the steps let be.
export const mapUpTo = (from, to, per, by) => {
  if (!int(from) || !int(to)) return bail('a range of these kinds')
  const out = []
  for (let n = from; n < to; n++) {
    cost(per)
    out.push(by(n))
  }
  return out
}

// True and false, and nothing else: a value that was forgotten is neither, and the evaluator says what it is then.
export const B = (v) => (v === true ? true : v === false ? false : bail('a condition that is no Bool'))
export const not = (v) => !B(v)

// Two values of one kind that JavaScript compares as the evaluator does: whole numbers, texts, by their units of
// UTF-16, which is the order of the specification (docs/spec/values.md), and true and false.
const plain = (a, b) => {
  const kind = typeof a
  if (kind !== typeof b) return false
  if (kind === 'string') return cost(Math.min(a.length, b.length) >> 4), true
  return kind === 'number' || kind === 'boolean'
}
export const eq = (a, b) => {
  if (plain(a, b)) return a === b
  if (a instanceof Id && b instanceof Id) return a.hex === b.hex
  if (a instanceof Tag && b instanceof Tag) return a.name === b.name
  return bail('== of these kinds')
}
export const ne = (a, b) => !eq(a, b)
const ordered = (a, b) => (plain(a, b) && typeof a !== 'boolean' ? true : bail('an order of these kinds'))
export const lt = (a, b) => ordered(a, b) && a < b
export const le = (a, b) => ordered(a, b) && a <= b
export const gt = (a, b) => ordered(a, b) && a > b
export const ge = (a, b) => ordered(a, b) && a >= b

// Whether a value is none (read.rs, `is`): what was forgotten is, and what reaches only another window, which is
// sealed here.
export const isNone = (v) => v === null || v === FORGOTTEN || v === SEALED
// Whether a value is a tag, by its name, with the values it holds or with none; of an Option, whether what it holds is.
export const isTag = (v, name) => {
  if (v instanceof Some) v = v.value
  return (v instanceof Tag || v instanceof Held) && v.name === name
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

// A field of a record, and of the record an Option holds (eval/read.rs, `found`): none of none, what was forgotten
// of what was, and a person's value as the value it is, which is how the evaluator reads one.
export const field = (v, name) => {
  if (v instanceof Some) v = v.value
  if (v === null) return null
  if (v === FORGOTTEN) return FORGOTTEN
  if (isRec(v) && name in v) {
    const held = v[name]
    return held instanceof Personal ? held.value : held
  }
  return bail(`the field ${name} of what is no record`)
}
// A person's field (Op::FieldOr): once the person is forgotten it reads as the empty value of its kind, which the
// checker wrote beside it.
export const fieldOr = (v, name, blank) => {
  const held = field(v, name)
  return held === FORGOTTEN ? blank : held
}

// A text as `contains` reads it (Op::Contains), whole, for its steps: one that was forgotten is read as no text.
const read = (v) => {
  if (v === FORGOTTEN) return false
  if (typeof v !== 'string') return bail('contains of these kinds')
  cost(v.length >> 4)
  return true
}
// Whether a text has another in it. A text that was forgotten has none, and is in none. The units of UTF-16 of one
// are among those of the other where its characters are among the other's, since no text holds half of a pair.
export const contains = (a, b) => {
  const [whole, part] = [read(a), read(b)]
  return whole && part && a.includes(b)
}

// How many characters a text has, which are not its units of UTF-16: a pair of them is one. How many values a list
// has, and a map or a set (Lib::Length). The evaluator reads it where it is kept, at no step. A method of the library
// is asked of a person's value as of the value it is, and so are these.
export const length = (v) => {
  if (v instanceof Personal) v = v.value
  if (Array.isArray(v)) return v.length
  if (v instanceof Entries) return v.entries.length
  if (typeof v !== 'string') return bail('the length of this kind')
  let pairs = 0
  for (let at = 0; at < v.length; at++) if ((v.charCodeAt(at) & 0xfc00) === 0xdc00) pairs++
  return v.length - pairs
}

// The key a value is in a map or a set (value/key.rs), as a text: two values give the same one when they are one
// key, and no others do, since each part says its kind and where it ends. A key is of the kinds here, or the
// evaluator's: a number that is no Int, an amount, a day, a tag that holds values.
const keyOf = (v) => {
  switch (typeof v) {
    case 'number':
    case 'bigint':
      return `i${v}`
    case 'string':
      return `t${v.length}:${v}`
    case 'boolean':
      return v ? 'y' : 'n'
  }
  if (v instanceof Id) return `#${v.hex}`
  if (v instanceof Tag) return `@${v.name.length}:${v.name}`
  if (v instanceof Tuple) return `(${v.values.map(keyOf).join()})`
  return bail('a key of this kind')
}
// The keys of a map or a set, made once for as long as it is held; none of one with a key that is the evaluator's.
const keys = new WeakMap()
const keysOf = (held) => {
  let known = keys.get(held)
  if (known === undefined) {
    try {
      known = new Set(held.entries.map((entry) => keyOf(entry[0])))
    } catch (stop) {
      if (!(stop instanceof Engine)) throw stop
      known = null
    }
    keys.set(held, known)
  }
  return known ?? bail('a map or a set with a key of this kind')
}
// What of a key is read each time it is compared with another (library.rs, `whole`): a text by its length, a tuple
// by its parts.
const weight = (v) => {
  if (typeof v === 'string') return v.length >> 4
  return v instanceof Tuple ? v.values.reduce((sum, part) => sum + 1 + weight(part), 0) : 0
}
// Whether a map has a key, or a set a value (Ask::Has): the evaluator halves what it looks among until one is left,
// and counts the key at each (`sought`). What was forgotten is no key, and nothing is found at it.
export const has = (held, key) => {
  if (held instanceof Personal) held = held.value
  if (key instanceof Personal) key = key.value
  if (!(held instanceof Entries)) return bail('has of this kind')
  cost((32 - Math.clz32(held.entries.length)) * (1 + weight(key)))
  return key !== FORGOTTEN && keysOf(held).has(keyOf(key))
}

// The name of a tag as a text shows it: a tag of a module, `orders.Paid`, is shown as its own name.
const own = (name) => name.slice(name.lastIndexOf('.') + 1)
// A value as a program shows it (rest.rs, `show`), of the kinds whose holes are compiled: a text as it is, a whole
// number by its digits, true and false, an identity, a tag by its own name.
export const shown = (v) => {
  switch (typeof v) {
    case 'string':
      return v
    case 'number':
    case 'bigint':
      return String(v)
    case 'boolean':
      return v ? 'true' : 'false'
  }
  if (v instanceof Id) return v.hex
  if (v instanceof Tag) return own(v.name)
  return bail('a text of this kind')
}
// The digits after the point of an amount, for the currencies that have not two (value/mod.rs, `Currency::digits`).
const DIGITS = new Map([
  ...['BIF', 'CLP', 'DJF', 'GNF', 'ISK', 'JPY', 'KMF', 'KRW', 'PYG', 'RWF', 'UGX', 'UYI', 'VND', 'VUV', 'XAF', 'XOF', 'XPF'].map((code) => [code, 0]),
  ...['BHD', 'IQD', 'JOD', 'KWD', 'LYD', 'OMR', 'TND'].map((code) => [code, 3]),
  ...['CLF', 'UYW'].map((code) => [code, 4]),
])
// An amount as a program shows it (value/mod.rs, `put`): its currency, then the number of it in whole units,
// `EUR 12.50`, `JPY 1200`, the sign of one that is owed before the currency.
export const priced = (v) => {
  if (!(v instanceof Money) || !int(v.amount)) return bail('an amount of this kind')
  const digits = DIGITS.get(v.currency) ?? 2
  const unit = 10 ** digits
  const size = Math.abs(v.amount)
  const part = digits > 0 ? `.${String(size % unit).padStart(digits, '0')}` : ''
  return `${v.amount < 0 ? '-' : ''}${v.currency} ${(size - (size % unit)) / unit}${part}`
}
// A value in a hole of a text (rest.rs, `show_after`): what was forgotten shows nothing. `show` is how a value of the
// kind of the hole is shown, when it is none of those `shown` shows.
export const H = (v, show = shown) => {
  if (v === FORGOTTEN) return ''
  return show(v)
}
