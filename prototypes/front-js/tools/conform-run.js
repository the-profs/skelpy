// The pures the prototype wrote as JavaScript, run on the arguments of the conformance record, and the bytes each
// gives held to the record. This file runs as it is in Node and in a page, so that the same calls are made in each
// engine of JavaScript: V8, SpiderMonkey and JavaScriptCore.
//
// `bundle` is what tools/conform.mjs makes: for each program the code of its pures and what it shares, and the calls
// of the record. What comes back counts the calls by how they ended, and lists those that gave another value than the
// record's, or failed in a way that is no call for the engine.
import { decode, encode, hex, unhex } from '../runtime/codec.js'
import * as kinds from '../runtime/kinds.js'
import * as values from '../runtime/values.js'

// The most bytes of a value the record writes whole: a longer one is its length and the start of its hash.
const WHOLE = 4096
async function inRecord(bytes) {
  if (bytes.length <= WHOLE) return hex(bytes)
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes))
  return `${bytes.length}:${hex(hash).slice(0, 24)}`
}

export async function run(bundle) {
  const count = { written: 0, ofWritten: 0, same: 0, engine: 0, stops: 0, different: [], crashed: [], asRan: [] }
  const made = new Map()
  for (const { file, code, shared } of bundle.programs) {
    const held = new Map(shared.map(([name, bytes]) => [name, decode(unhex(bytes))]))
    // The names of the program: one that is not there is for the engine.
    const e = new Proxy({}, { get: (_, name) => (held.has(name) ? held.get(name) : values.bail(`the name ${String(name)}`)) })
    const fns = new Function('V', 'K', 'e', code)(values, kinds, e)
    count.written += Object.keys(fns).length
    made.set(file, fns)
  }
  // Why a call that the evaluator answers asked for the engine as it ran.
  const asRan = new Map()
  for (const line of bundle.calls) {
    const fn = made.get(line.file)?.[line.pure]
    if (!fn) continue
    count.ofWritten += 1
    let gave
    try {
      gave = await inRecord(encode(fn(...line.args.map((arg) => decode(unhex(arg))))))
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
  count.asRan = [...asRan].sort((a, b) => b[1] - a[1])
  return count
}
