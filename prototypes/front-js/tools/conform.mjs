// The expressions the prototype writes as JavaScript, held to the record of what an evaluator gives
// (conformance/spec/eval.jsonl): each pure of each program of the conformance suite, called on the arguments of the
// record, must give the bytes the record says, or say that it needs the engine. It must never give another value,
// and never a value where the evaluator stops.
//
//   node tools/conform.mjs <the pures, as tools/pures wrote them> <eval.jsonl> [<where to write the calls for a page>]
//
// The calls are made here, in Node, by tools/conform-run.js. Written to a file, they are what tools/conform-browsers.mjs
// gives the same conform-run.js in a page of each browser.
import { readFileSync, writeFileSync } from 'node:fs'
import { decode } from '../runtime/codec.js'
import { compile } from './compile.mjs'
import { run } from './conform-run.js'

const [written, record, out] = process.argv.slice(2)
const programs = new Map(decode(new Uint8Array(readFileSync(written))).map((one) => [one.file, one.pures]))
const lines = readFileSync(record, 'utf8').split('\n').filter(Boolean).map((line) => JSON.parse(line))

// What each program shares starts with, for the pures that read it: one the record does not write whole, or that
// stopped, is not there, and a pure that reads it needs the engine.
const shared = new Map()
for (const line of lines) {
  if (line.shared === undefined) continue
  if (!shared.has(line.file)) shared.set(line.file, [])
  if (line.value !== undefined && /^[0-9a-f]*$/.test(line.value)) shared.get(line.file).push([line.shared, line.value])
}

// Each program whose pures the record calls, its pures written once.
const bundle = { programs: [], calls: [] }
const count = { programs: 0, pures: 0, calls: 0 }
const reasons = new Map()
const seen = new Set()
const take = (file, names) => (names.size ? `const { ${[...names].join(', ')} } = ${file}; ` : '')
for (const line of lines) {
  if (line.pure === undefined) continue
  count.calls += 1
  bundle.calls.push({ file: line.file, pure: line.pure, args: line.args, value: line.value, error: line.error })
  if (seen.has(line.file)) continue
  seen.add(line.file)
  const pures = programs.get(line.file)
  if (!pures) continue
  count.programs += 1
  count.pures += pures.length
  const { used, code, why } = compile({ k: 'pures', pures }, {}, '.')
  for (const reason of why.values()) {
    const said = reason.replace(/the pure \S+, which/, 'a pure which')
    reasons.set(said, (reasons.get(said) ?? 0) + 1)
  }
  bundle.programs.push({ file: line.file, code: `${take('V', used.get('values'))}${take('K', used.get('kinds'))}${code}`, shared: shared.get(line.file) ?? [] })
}
if (out) writeFileSync(out, JSON.stringify(bundle))

const ran = await run(bundle)
console.log(`${count.programs} programs, ${count.pures} pures: ${ran.written} written as JavaScript, ${count.pures - ran.written} need the engine`)
console.log(`${count.calls} calls in the record, ${ran.ofWritten} of pures written as JavaScript:`)
console.log(`  ${ran.same} gave the bytes of the record`)
console.log(`  ${ran.engine} said they need the engine as they ran, ${ran.stops} of them where the evaluator stops`)
console.log(`  ${ran.different.length} gave another value`)
console.log(`  ${ran.crashed.length} failed otherwise`)
for (const one of [...ran.different, ...ran.crashed].slice(0, 40)) console.log(`    ${one}`)
console.log('\nWhy a pure needs the engine:')
for (const [reason, times] of [...reasons].sort((a, b) => b[1] - a[1])) console.log(`  ${String(times).padStart(4)}  ${reason}`)
console.log('\nWhy a call the evaluator answers needs the engine as it runs:')
for (const [reason, times] of ran.asRan) console.log(`  ${String(times).padStart(4)}  ${reason}`)
process.exit(ran.different.length || ran.crashed.length ? 1 : 0)
