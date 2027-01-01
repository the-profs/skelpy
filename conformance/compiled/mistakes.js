// Mistakes made on purpose in what compiled code computes with (crates/skelpy-front/js/values.js), for the rules it
// keeps (docs/design/compiled.md, "The rule of the same result"). `scripts/compiled.ts` makes each in a copy of what
// `skelpy-compiled` wrote and makes the calls again: a call must be said apart, or the calls hold that rule no more
// and one is missing from `edges.sky` or from `src/edges.rs`.
//
// Each is a text of `values.js` and what takes its place. A text that is not there exactly once is said too, so a
// rule that is written again keeps its mistake. A mistake gives another value, or a value where the evaluator stops,
// or fewer steps: code that only leaves more to the evaluator is slower and right, and no call can say it.
export const mistakes = [
  { what: 'a whole number past 2^53 is kept', from: 'Number.isSafeInteger(n) ?', to: 'true ?' },
  { what: 'a sum of any kind', from: "(int(a) && int(b) ? safe(a + b, '+') : bail('+ of these kinds'))", to: 'a + b' },
  {
    what: 'a difference of any kind',
    from: "(int(a) && int(b) ? safe(a - b, '-') : bail('- of these kinds'))",
    to: 'a - b',
  },
  {
    what: 'a product of any kind',
    from: "(int(a) && int(b) ? safe(a * b, '*') : bail('* of these kinds'))",
    to: 'a * b',
  },
  { what: 'the opposite of any kind', from: "(int(a) ? -a || 0 : bail('- of this kind'))", to: '-a || 0' },
  { what: 'a division rounded to the nearest', from: '(a - (a % b)) / b + 0', to: 'Math.round(a / b) + 0' },
  { what: 'a division rounded down', from: '(a - (a % b)) / b + 0', to: 'Math.floor(a / b) + 0' },
  { what: 'a division by zero answered', from: 'int(b) && b !== 0 ? (a - (a % b))', to: 'int(b) ? (a - (a % b))' },
  {
    what: 'what is left over of a division by zero answered',
    from: 'int(b) && b !== 0 ? (a % b)',
    to: 'int(b) ? (a % b)',
  },
  {
    what: 'what is left over with the sign of the divisor',
    from: '? (a % b) + 0 :',
    to: '? (((a % b) + b) % b) + 0 :',
  },
  {
    what: 'two values of any kind put one after the other',
    from: "(typeof a === 'string' && typeof b === 'string' ? made(a + b) : bail('+ of these kinds'))",
    to: 'made(String(a) + String(b))',
  },
  { what: 'a text longer than a text may be', from: 'text.length <= LONGEST ?', to: 'true ?' },
  { what: 'a range that holds its end', from: 'n < to; n++) out.push(n)', to: 'n <= to; n++) out.push(n)' },
  {
    what: 'a condition of any value',
    from: "(v === true ? true : v === false ? false : bail('a condition that is no Bool'))",
    to: '!!v',
  },
  { what: 'two values of two kinds compared', from: '  if (kind !== typeof b) return false\n', to: '' },
  { what: 'two identities always equal', from: 'return a.hex === b.hex', to: 'return true' },
  { what: 'two tags always equal', from: 'return a.name === b.name', to: 'return true' },
  {
    what: 'two values of any kind equal when they are one',
    from: "return bail('== of these kinds')",
    to: 'return a === b',
  },
  {
    what: 'an order of any kind',
    from: "(plain(a, b) && typeof a !== 'boolean' ? true : bail('an order of these kinds'))",
    to: 'true',
  },
  {
    what: 'what was forgotten is not none',
    from: 'v === null || v === FORGOTTEN || v === SEALED',
    to: 'v === null || v === SEALED',
  },
  {
    what: 'what is sealed is not none',
    from: 'v === null || v === FORGOTTEN || v === SEALED',
    to: 'v === null || v === FORGOTTEN',
  },
  {
    what: 'a tag of any name',
    from: '(v instanceof Tag || v instanceof Held) && v.name === name',
    to: 'v instanceof Tag || v instanceof Held',
  },
  {
    what: 'the tag an Option holds not looked for',
    from: '  if (v instanceof Some) v = v.value\n  return (v instanceof Tag',
    to: '  return (v instanceof Tag',
  },
  {
    what: 'a place of none is what was forgotten',
    from: '  if (v === null) return null\n  if (v === FORGOTTEN) return FORGOTTEN\n  if (v instanceof Tuple',
    to: '  if (v === null) return FORGOTTEN\n  if (v === FORGOTTEN) return FORGOTTEN\n  if (v instanceof Tuple',
  },
  {
    what: 'a place of what was forgotten is none',
    from: '  if (v === null) return null\n  if (v === FORGOTTEN) return FORGOTTEN\n  if (v instanceof Tuple',
    to: '  if (v === null) return null\n  if (v === FORGOTTEN) return null\n  if (v instanceof Tuple',
  },
  {
    what: "a person's value at a place kept a person's",
    from: '    const held = v.values[at]\n    return held instanceof Personal ? held.value : held',
    to: '    return v.values[at]',
  },
  {
    what: 'a field of none is what was forgotten',
    from: '  if (v === null) return null\n  if (v === FORGOTTEN) return FORGOTTEN\n  if (isRec(v)',
    to: '  if (v === null) return FORGOTTEN\n  if (v === FORGOTTEN) return FORGOTTEN\n  if (isRec(v)',
  },
  {
    what: 'a field of what was forgotten is none',
    from: '  if (v === null) return null\n  if (v === FORGOTTEN) return FORGOTTEN\n  if (isRec(v)',
    to: '  if (v === null) return null\n  if (v === FORGOTTEN) return null\n  if (isRec(v)',
  },
  {
    what: "a person's value in a field kept a person's",
    from: '    const held = v[name]\n    return held instanceof Personal ? held.value : held',
    to: '    return v[name]',
  },
  {
    what: "a forgotten person's field not read as the empty value",
    from: 'return held === FORGOTTEN ? blank : held',
    to: 'return held',
  },
  {
    what: 'what was forgotten shown by a word',
    from: "if (v === FORGOTTEN) return ''",
    to: "if (v === FORGOTTEN) return 'forgotten'",
  },
  {
    what: 'true and false shown with a capital',
    from: "return v ? 'true' : 'false'",
    to: "return v ? 'True' : 'False'",
  },
  {
    what: 'an identity shown as nothing',
    from: 'if (v instanceof Id) return v.hex',
    to: "if (v instanceof Id) return ''",
  },
  { what: 'a value of any kind shown in a text', from: "return bail('a text of this kind')", to: 'return String(v)' },
  { what: 'no steps counted', from: 'if ((left -= steps) < 0) bail(', to: 'if (false) bail(' },
  { what: 'a text made counts no steps', from: '? (cost(text.length >> 2), text) :', to: '? text :' },
  {
    what: 'two texts compared count no steps',
    from: 'return cost(Math.min(a.length, b.length) >> 4), true',
    to: 'return true',
  },
  { what: 'a range counts no steps', from: '  cost(out.length)\n', to: '' },
  {
    what: 'a text looked for in the one it is asked of, the other way round',
    from: 'return whole && part && a.includes(b)',
    to: 'return whole && part && b.includes(a)',
  },
  {
    what: 'what was forgotten has every text in it',
    from: 'return whole && part && a.includes(b)',
    to: 'return !(whole && part) || a.includes(b)',
  },
  { what: 'a text read for another counts no steps', from: '  cost(v.length >> 4)\n  return true', to: '  return true' },
  { what: 'the length of a text in units of UTF-16', from: 'return v.length - pairs', to: 'return v.length' },
  {
    what: 'a whole number and the text of its digits are one key',
    from: 'return `t${v.length}:${v}`',
    to: 'return `i${v}`',
  },
  {
    what: 'a key that is a text does not say where it ends',
    from: 'return `t${v.length}:${v}`',
    to: 'return `t${v}`',
  },
  { what: 'true and false are one key', from: "return v ? 'y' : 'n'", to: "return 'y'" },
  { what: 'every identity is one key', from: 'return `#${v.hex}`', to: "return '#'" },
  { what: 'every tag is one key', from: 'return `@${v.name.length}:${v.name}`', to: "return '@'" },
  {
    what: 'a tuple is the same key with its parts in another order',
    from: 'v.values.map(keyOf).join()',
    to: 'v.values.map(keyOf).sort().join()',
  },
  {
    what: 'a map is asked for a value as for a key',
    from: 'keyOf(entry[0])',
    to: 'keyOf(entry[entry.length - 1])',
  },
  {
    what: 'what was forgotten is in every set',
    from: 'return key !== FORGOTTEN && keysOf(held).has(keyOf(key))',
    to: 'return key === FORGOTTEN || keysOf(held).has(keyOf(key))',
  },
  {
    what: 'a key looked for counts no steps',
    from: '  cost((32 - Math.clz32(held.entries.length)) * (1 + weight(key)))\n',
    to: '',
  },
  {
    what: 'a key looked for among many counts as among two',
    from: 'cost((32 - Math.clz32(held.entries.length)) * (1 + weight(key)))',
    to: 'cost(1 + weight(key))',
  },
  {
    what: 'a tuple looked for counts as the texts it holds',
    from: 'sum + 1 + weight(part)',
    to: 'sum + weight(part)',
  },
  {
    what: 'a long text looked for counts as a short one',
    from: "if (typeof v === 'string') return v.length >> 4\n  return v instanceof Tuple",
    to: 'return v instanceof Tuple',
  },
  {
    what: 'a turn of a map over a list counts no steps',
    from: '    cost(per)\n    out.push(by(item))',
    to: '    out.push(by(item))',
  },
  {
    what: 'a turn of a map over a range counts no steps',
    from: '    cost(per)\n    out.push(by(n))',
    to: '    out.push(by(n))',
  },
  { what: 'a map gives its values from the last', from: 'out.push(by(item))', to: 'out.unshift(by(item))' },
  {
    what: 'a range that is mapped has its end in it',
    from: 'for (let n = from; n < to; n++) {\n    cost(per)',
    to: 'for (let n = from; n <= to; n++) {\n    cost(per)',
  },
]
