// Makes the calls of `calls.json` in JavaScript, in Node or in a browser, and says each that is not the evaluator's
// (docs/design/compiled.md, "The rule of the same result"). `skelpy-compiled` writes this beside the modules it
// compiles, so that it and they compute with the same `runtime/values.js`.
//
// A call may end in two ways. It gives a value: then the bytes of the value are the bytes of what the evaluator
// gives, and the steps it counted are no fewer than the evaluator's. Or it stops and leaves the call to the evaluator
// (`Engine`), which is always right. Anything else is said: another value, a value where the evaluator stops, fewer
// steps, a mistake of JavaScript.
import { decode, encode, hex, unhex } from './runtime/codec.js'
import { Engine, begin, counted } from './runtime/values.js'

// `programs` is what `calls.json` holds, and `load` gives a module of them by its name. Of each program: the values
// its calls are made of, as their bytes, and each call as the pure, its arguments, the value the evaluator gives, none
// (-1) when it stops, and the steps it counts. What this gives back: how many calls it made, how many of them
// JavaScript answered, and each that is apart. It stops once `enough` of them are, for what asks only whether one is.
export async function same(programs, load, enough = Infinity) {
  const apart = []
  let calls = 0
  let answered = 0
  for (const program of programs) {
    const { pures } = await load(program.module)
    const names = Object.create(null)
    for (const [name, bytes] of Object.entries(program.names)) names[name] = decode(unhex(bytes))
    // What reads the arguments and writes the answers is held as well: a value read and written back is its bytes.
    for (const bytes of program.values) {
      if (hex(encode(decode(unhex(bytes)))) !== bytes) apart.push(`${program.file}: ${bytes} is written back as others`)
    }
    for (const [pure, args, gives, steps] of program.calls) {
      if (apart.length >= enough) return { calls, answered, apart }
      calls += 1
      const name = program.pures[pure]
      const given = () => args.map((arg) => program.values[arg]).join(', ')
      const say = (what) => apart.push(`${program.file}: ${name}(${given()}) ${what}`)
      let value
      begin()
      try {
        value = hex(encode(pures[name](names, ...args.map((arg) => decode(unhex(program.values[arg]))))))
      } catch (err) {
        if (!(err instanceof Engine)) say(`throws ${err}`)
        continue
      }
      answered += 1
      if (gives < 0) say(`gives ${value} where the evaluator stops`)
      else if (value !== program.values[gives]) say(`gives ${value}, and the evaluator ${program.values[gives]}`)
      else if (counted() < steps) say(`counts ${counted()} steps, and the evaluator ${steps}`)
    }
  }
  return { calls, answered, apart }
}
