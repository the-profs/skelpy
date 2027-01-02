// The engine as a page asks it (docs/design/compiled.md, "The engine as a reserve"): the evaluator, a module of
// WebAssembly (crates/skelpy-engine), which a screen gives the expressions its own code does not compute, once, and
// asks each by its place. What is given and answered is a value as its bytes, written where the module says
// (crates/skelpy-engine/src/abi.rs). A page that asks the engine nothing never reads this module, nor the engine.
import { decode, encode } from './codec.js'
import { rest } from './values.js'

// What the module of the engine gives: its memory and its functions.
let engine
// The window an expression is being asked of, which is asked what only a page knows.
let asking
// What the engine holds of each window: the number it knows the window by, what gave the expressions it was last
// asked of, and each name it was told, with the value it was told.
const windows = new WeakMap()
let numbered = 0
// A window that is gone is one the engine holds the names of no more.
const leaving = new FinalizationRegistry((id) => engine.clear(id))

const bytesAt = (where, len) => new Uint8Array(engine.memory.buffer, where, len)
// A value written where the engine reads: how many bytes it is.
const give = (value) => {
  const bytes = encode(value)
  bytesAt(engine.input(bytes.length), bytes.length).set(bytes)
  return bytes.length
}
// What the engine wrote, read where it is: a value that is read keeps nothing of the bytes it is read from.
const taken = (len) => decode(bytesAt(engine.output(), len))

// What only a page knows, asked by the engine as it works an expression out: whether a call of an effect given these
// first is on its way (`q`), why the last one was refused (`f`), whether the window lost its server (`o`), whether a
// person was forgotten (`n`). A window that does not know one of the last two is one no screen asks it of.
const pageKnows = (what, len) => {
  const [of, first] = taken(len)
  if (what === 0) return asking.q(of, first) ? 1 : 0
  if (what === 1) return give(asking.f(of, first))
  if (what === 2) return asking.o && asking.o() ? 1 : 0
  return asking.n && asking.n(of) ? 1 : 0
}

// The engine starts: its module as a browser fetches it, or as its bytes. One that a server sends as another kind of
// file than it is, which a browser does not compile as it comes, is compiled once it came.
export const start = async (module) => {
  const page = { page: { asked: pageKnows } }
  const came = await module
  const streams = came instanceof Response && came.headers.get('content-type') === 'application/wasm'
  const ready = streams
    ? WebAssembly.instantiateStreaming(came, page)
    : WebAssembly.instantiate(came instanceof Response ? await came.arrayBuffer() : came, page)
  engine = (await ready).instance.exports
}
// The engine of the page, fetched once for every screen that asks it: again when it did not come.
let starting = null
const started = () => {
  starting ||= start(fetch(new URL('./engine.wasm', import.meta.url))).catch((stop) => {
    starting = null
    throw stop
  })
  return starting
}

// A window as the engine knows it. One that shows another screen starts again there with no name.
const knownAs = (w, load) => {
  let held = windows.get(w)
  if (!held) {
    windows.set(w, (held = { id: ++numbered, load, told: new Map() }))
    leaving.register(w, held.id)
  }
  if (held.load !== load) {
    engine.clear(held.id)
    held.told.clear()
    held.load = load
  }
  return held
}

// What a screen gives the engine, as the text its module carries the bytes in: what asks an expression of it. That
// is given the window, the place of the expression, and the values of the names bound around it, in the order the
// screen gave them, and gives what the screen asked of the expression there: its value, the text a page shows of it,
// what an attribute given it holds, whether it holds, or its rows. After it, `b` holds what a condition bound, and
// `s` why the expression stopped, or null. One that stopped gives what an empty text does, or nothing at all where its
// value is asked, and is said.
//
// The engine reads the names of the window as it was last told them, so before an expression is asked each name that
// what the screen gave reads is told again when the window holds another value by it. The steps the expression takes
// are taken from those the engine has of what the page works out at one time.
export const load = async (text) => {
  if (!engine) await started()
  const bytes = Uint8Array.from(atob(text), (letter) => letter.charCodeAt(0))
  bytesAt(engine.input(bytes.length), bytes.length).set(bytes)
  const at = engine.load(bytes.length)
  const names = taken(engine.names(at))
  const ask = (w, expr, ...bound) => {
    const held = knownAs(w, at)
    for (const name of names) {
      const value = name in w.r ? w.r[name] : w.e[name]
      if (held.told.get(name) === value) continue
      held.told.set(name, value)
      engine.set(held.id, give(value === undefined ? [name] : [name, value]))
    }
    asking = w
    const [spent, stopped, value, binds] = taken(engine.ask_of(held.id, at, expr, give(bound), rest(0)))
    rest(spent)
    if (stopped !== null) console.error(`skelpy: ${stopped}`)
    ask.b = binds || []
    ask.s = stopped
    return value
  }
  return ask
}
