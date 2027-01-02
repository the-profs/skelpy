// Asks the engine each call of `asked.json`, in Node or in a browser, and says each it does not answer as the
// evaluator does (docs/design/compiled.md, "The engine as a reserve"). `skelpy-compiled` writes this beside the
// engine and what asks it (`runtime/engine.js`), so that the two are those a page is given.
//
// The engine never leaves a call to another: of each it gives the bytes of the value the evaluator gives, or stops
// where the evaluator stops and says why in the same words, and counts the steps the evaluator counts. Anything else
// is said.
import { decode, encode, hex, unhex } from './runtime/codec.js'
import { load, start } from './runtime/engine.js'
import { Some } from './runtime/kinds.js'
import { STEPS, begin, cost, counted } from './runtime/values.js'

// How many calls of a program are asked again with few steps left, and how many after the engine was given the
// program a second time.
const WITHIN = 3
const AGAIN = 40

// Two sums of bytes, each of 32 bits, as what wrote the calls works them out (conformance/compiled/src/asked.rs,
// `sums`).
const sums = (bytes) => {
  let [a, b] = [0x811c9dc5, 5381]
  for (let at = 0; at < bytes.length; at++) {
    a = Math.imul(a ^ bytes[at], 0x01000193)
    b = Math.imul(b, 33) ^ bytes[at]
  }
  return [a >>> 0, b >>> 0]
}

// `programs` is what `asked.json` holds, and `module` the engine, as its bytes or as a browser fetches it. Of each
// program: what a screen gives the engine, the names its pures read, the values its calls are made of, as their
// bytes, and each call as the place of the expression, its arguments, what the evaluator gives, and the steps it
// counts. What it gives is a value of those, the words it stops with, or, of a value of many bytes, how long it is
// and the sums of its bytes. A call may say what a condition bound too. What this gives back: how many calls it
// made, and each that is apart. It stops once `enough` of them are, for what asks only whether one is.
export async function asked(programs, module, enough = Infinity) {
  await start(module)
  const apart = []
  let calls = 0
  // What a stop is said with is not what is read here.
  const error = console.error
  console.error = () => {}
  try {
    for (const program of programs) {
      let ask = load(program.data)
      // A window that holds the names the pures read. What only a page knows is the same of every window, as the
      // evaluator was given it (conformance/compiled/src/main.rs, `Server`): a call of `save` given 1 is on its way
      // and was refused as full, the window lost its server, and 2 was forgotten.
      const names = Object.create(null)
      for (const [name, bytes] of Object.entries(program.names)) names[name] = decode(unhex(bytes))
      const waits = (of, first) => of === 'save' && first.length === 1 && first[0] === 1
      const w = {
        e: names,
        r: Object.create(null),
        q: waits,
        f: (of, first) => (waits(of, first) ? new Some('full') : null),
        o: () => true,
        n: (who) => who === 2,
      }
      const same = (value, gives) => {
        if (typeof gives === 'number') return hex(encode(value)) === program.values[gives]
        const bytes = encode(value)
        const [a, b] = sums(bytes)
        return bytes.length === gives[0] && a === gives[1] && b === gives[2]
      }
      // A call is asked with so many steps left, and what it answers is held to what the evaluator gave.
      const one = ([at, args, gives, steps, binds], what, left = STEPS) => {
        calls += 1
        const given = () => args.map((arg) => program.values[arg]).join(', ')
        const say = (how) => apart.push(`${program.file}: ${program.pures[at]}(${given()})${what} ${how}`)
        begin()
        cost(STEPS - left)
        let value
        try {
          value = ask(w, at, ...args.map((arg) => decode(unhex(program.values[arg]))))
        } catch (err) {
          return say(`throws ${err}`)
        }
        const taken = counted() - (STEPS - left)
        const stopped = ask.s === null ? 'gives a value' : `stops with ${ask.s}`
        if (typeof gives === 'string') {
          if (ask.s !== gives) say(`${stopped}, and the evaluator stops with ${gives}`)
        } else if (ask.s !== null) say(`${stopped}, and the evaluator gives a value`)
        else if (!same(value, gives)) {
          say(`gives ${hex(encode(value)).slice(0, 200)}, and the evaluator ${program.values[gives] ?? gives}`)
        }
        if (taken !== steps) say(`counts ${taken} steps, and the evaluator ${steps}`)
        if (binds && hex(encode(ask.b)) !== hex(encode(binds.map((bound) => decode(unhex(program.values[bound]))))))
          say(`binds ${hex(encode(ask.b))}, and not the values ${binds}`)
      }
      for (const call of program.calls) {
        if (apart.length >= enough) return { calls, apart }
        one(call, '')
      }
      // The steps the engine may take are those the page has left. A call that gives a value gives it with one
      // step more than it takes left, which what walks a few values asks for and does not take, and with one fewer
      // than it takes it stops for them.
      const valued = program.calls.filter((call) => typeof call[2] !== 'string' && call[3] > 0).slice(0, WITHIN)
      for (const call of valued) {
        one(call, ' with a step more than it takes left', call[3] + 1)
        calls += 1
        begin()
        cost(STEPS - (call[3] - 1))
        const say = (how) => apart.push(`${program.file}: ${program.pures[call[0]]} with a step too few ${how}`)
        try {
          ask(w, call[0], ...call[1].map((arg) => decode(unhex(program.values[arg]))))
          if (!ask.s?.startsWith('it takes more than')) say(ask.s === null ? 'gives a value' : `stops with ${ask.s}`)
        } catch (err) {
          say(`throws ${err}`)
        }
      }
      // The engine is given the program a second time, and asked of the same window: the names it was told for the
      // first are told again, each the value it was. The window now holds them as those of the screen it shows,
      // which are read before those it was opened with: those hold nothing.
      ask = load(program.data)
      w.r = names
      w.e = Object.create(null)
      for (const name of Object.keys(names)) w.e[name] = null
      for (const call of program.calls.slice(0, AGAIN)) one(call, ' given again')
      // Then the window holds no name, which the engine is told: the evaluator was given none.
      w.r = Object.create(null)
      w.e = Object.create(null)
      for (const call of program.bare) one(call, ' with no name')
      // It holds them again, and then is another window's screen: the engine is given the program a third time and
      // asked of a window that holds none, and the names it held of the second are gone with it.
      w.e = names
      for (const call of program.calls.slice(0, WITHIN)) one(call, ' with its names again')
      ask = load(program.data)
      w.e = Object.create(null)
      for (const call of program.bare) one(call, ' of another screen, with no name')
    }
  } finally {
    console.error = error
  }
  return { calls, apart }
}
