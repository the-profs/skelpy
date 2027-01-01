// What compiled code computes itself: the operations whose result in JavaScript is, by construction, the one the
// evaluator gives (crates/skelpy-core/src/eval/). Each reads the kinds it is sure of and nothing else. Given any
// other value, or a number that leaves the whole numbers JavaScript holds exactly, it does not guess: it stops with
// `Engine`, and the expression is the evaluator's to work out. A wrong answer is never given: a slow right one is.
import { FORGOTTEN, Held, Id, Personal, SEALED, Some, Tag, Tuple, isRec } from './kinds.js'

export class Engine extends Error {
  constructor(why) {
    super(`this needs the engine: ${why}`)
    this.why = why
  }
}
export const bail = (why) => {
  throw new Engine(why)
}

// The steps of what is worked out at one time (docs/reference.md, "Steps"). The evaluator counts them, and stops
// what takes more than it may. Compiled code counts no fewer than the evaluator would, at each function it enters
// and for what each operation reads, so what would stop there is given to the evaluator here, which says so.
export const STEPS = 10_000_000
let left = STEPS
// A paint, or a call by itself, begins.
export const begin = () => {
  left = STEPS
}
// How many steps were counted since.
export const counted = () => STEPS - left
export const cost = (steps) => {
  if ((left -= steps) < 0) bail('more steps than what is worked out at one time may take')
}

// A name of the program, which what a function is given first holds (Op::Name). One that nothing gives stops the
// evaluator.
export const N = (e, name) => {
  const held = e[name]
  return held !== undefined ? held : bail(`the name ${name}, which nothing gives`)
}

const int = (v) => typeof v === 'number'
// A zero is the zero: JavaScript has one with a sign, which a product by nothing gives, and the evaluator has none.
const safe = (n, op) => (Number.isSafeInteger(n) ? n + 0 : bail(`${op} past 2^53`))
// A text the evaluator may hold is 16 MiB of UTF-8 at most (TEXT_BYTES_MOST), where it stops: one that could be
// longer, counted as three bytes for each unit of UTF-16, is the evaluator's to make or to refuse. Its steps are one
// for each 64 bytes, and for each 16 of what is written out into it, which a unit in four is no fewer than.
const LONGEST = Math.floor((16 << 20) / 3)
export const made = (text) =>
  text.length <= LONGEST ? (cost(text.length >> 2), text) : bail('a text near the longest a text may be')

// Whole numbers, while both are and the result stays one that JavaScript holds exactly: the evaluator's are of 64
// bits.
export const add = (a, b) => (int(a) && int(b) ? safe(a + b, '+') : bail('+ of these kinds'))
export const sub = (a, b) => (int(a) && int(b) ? safe(a - b, '-') : bail('- of these kinds'))
// A product is exact when it is a safe integer: two safe integers whose product is one have no rounding on the way.
export const mul = (a, b) => (int(a) && int(b) ? safe(a * b, '*') : bail('* of these kinds'))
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

// The name of a tag as a text shows it: a tag of a module, `orders.Paid`, is shown as its own name.
const own = (name) => name.slice(name.lastIndexOf('.') + 1)
// A value in a hole of a text (rest.rs, `show_after`), of the kinds whose holes are compiled: a text as it is, a whole
// number by its digits, true and false, an identity, a tag by its own name. What was forgotten shows nothing.
export const H = (v) => {
  switch (typeof v) {
    case 'string':
      return v
    case 'number':
      return String(v)
    case 'boolean':
      return v ? 'true' : 'false'
  }
  if (v === FORGOTTEN) return ''
  if (v instanceof Id) return v.hex
  if (v instanceof Tag) return own(v.name)
  return bail('a text of this kind')
}
