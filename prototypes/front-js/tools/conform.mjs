// The expressions the prototype writes as JavaScript, held to the record of what an evaluator gives
// (conformance/spec/eval.jsonl): each pure of each program of the conformance suite, called on the arguments of the
// record, must give the bytes the record says, or say that it needs the engine. It must never give another value,
// and never a value where the evaluator stops.
//
//   node tools/conform.mjs <the pures, as tools/pures wrote them> <eval.jsonl>
import { createHash } from 'node:crypto'
import { readFileSync } from 'node:fs'
import { decode, encode, hex, unhex } from '../runtime/codec.js'
import * as kinds from '../runtime/kinds.js'
import * as values from '../runtime/values.js'
import { compile } from './compile.mjs'

const [written, record] = process.argv.slice(2)
const programs = new Map(decode(new Uint8Array(readFileSync(written))).map((one) => [one.file, one.pures]))
const lines = readFileSync(record, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line))
// The most bytes of a value the record writes whole: a longer one is its length and the start of its hash.
const WHOLE = 4096
const inRecord = (bytes) => (bytes.length <= WHOLE ? hex(bytes) : `${bytes.length}:${createHash('sha256').update(bytes).digest('hex').slice(0, 24)}`)

// What each program shares starts with, for the pures that read it: one the record does not write whole, or that
// stopped, is not there, and a pure that reads it needs the engine.
const shared = new Map()
for (const line of lines) {
  if (line.shared === undefined) continue
  if (!shared.has(line.file)) shared.set(line.file, new Map())
  if (line.value !== undefined && /^[0-9a-f]*$/.test(line.value)) shared.get(line.file).set(line.shared, decode(unhex(line.value)))
}

const made = new Map()
const count = { programs: 0, pures: 0, written: 0, cases: 0, ofWritten: 0, same: 0, engine: 0, stops: 0, different: [], crashed: [] }
const reasons = new Map()
function functionsOf(file) {
  if (made.has(file)) return made.get(file)
  const pures = programs.get(file)
  if (!pures) return made.set(file, undefined).get(file)
  count.programs += 1
  count.pures += pures.length
  const { used, code, why } = compile({ k: 'pures', pures }, {}, '.')
  for (const reason of why.values()) reasons.set(reason.replace(/the pure \S+, which/, 'a pure which'), (reasons.get(reason.replace(/the pure \S+, which/, 'a pure which')) ?? 0) + 1)
  const held = shared.get(file) ?? new Map()
  // The names of the program: one that is not there is for the engine.
  const e = new Proxy({}, { get: (_, name) => (held.has(name) ? held.get(name) : values.bail(`the name ${String(name)}`)) })
  const take = (file, names) => (names.size ? `const { ${[...names].join(', ')} } = ${file}; ` : '')
  const fns = new Function('V', 'K', 'e', `${take('V', used.get('values'))}${take('K', used.get('kinds'))}${code}`)(values, kinds, e)
  count.written += Object.keys(fns).length
  return made.set(file, fns).get(file)
}

// Why a call that the evaluator answers asked for the engine as it ran.
const asRan = new Map()
for (const line of lines) {
  if (line.pure === undefined) continue
  count.cases += 1
  const fn = functionsOf(line.file)?.[line.pure]
  if (!fn) continue
  count.ofWritten += 1
  let gave
  try {
    gave = inRecord(encode(fn(...line.args.map((arg) => decode(unhex(arg))))))
  } catch (err) {
    if (err instanceof values.Engine) {
      count.engine += 1
      if (line.error !== undefined) count.stops += 1
      else asRan.set(err.why.replace(/ \S+$/, ''), (asRan.get(err.why.replace(/ \S+$/, '')) ?? 0) + 1)
      continue
    }
    count.crashed.push(`${line.file} ${line.pure}(${line.args.join(', ')}): ${err.message}`)
    continue
  }
  if (gave === line.value) count.same += 1
  else count.different.push(`${line.file} ${line.pure}(${line.args.join(', ')}): gave ${gave}, and the record says ${line.value ?? `error ${line.error}`}`)
}

console.log(`${count.programs} programs, ${count.pures} pures: ${count.written} written as JavaScript, ${count.pures - count.written} need the engine`)
console.log(`${count.cases} calls in the record, ${count.ofWritten} of pures written as JavaScript:`)
console.log(`  ${count.same} gave the bytes of the record`)
console.log(`  ${count.engine} said they need the engine as they ran, ${count.stops} of them where the evaluator stops`)
console.log(`  ${count.different.length} gave another value`)
console.log(`  ${count.crashed.length} failed otherwise`)
for (const one of [...count.different, ...count.crashed].slice(0, 40)) console.log(`    ${one}`)
console.log('\nWhy a pure needs the engine:')
for (const [reason, times] of [...reasons].sort((a, b) => b[1] - a[1])) console.log(`  ${String(times).padStart(4)}  ${reason}`)
console.log('\nWhy a call the evaluator answers needs the engine as it runs:')
for (const [reason, times] of [...asRan].sort((a, b) => b[1] - a[1])) console.log(`  ${String(times).padStart(4)}  ${reason}`)
process.exit(count.different.length || count.crashed.length ? 1 : 0)
