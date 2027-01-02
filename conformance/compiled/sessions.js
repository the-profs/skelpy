// Holds the session of a compiled page (crates/skelpy-front/js/session.js) to the client's
// (crates/skelpy-client/src/session.rs): what `skelpy-compiled` wrote of each window, the things it did and the
// messages a server sent it, is done again here, in Node and in a browser, and after each the session is to have
// written the same bytes and to hold the same values as the client's did. And the rows, the maps, and the sets a
// delta leaves are to be those it leaves the client.

import { applyDelta, entriesAfter, equal, rowsAfter, session } from './runtime/session.js'
import { decode, encode, hex, unhex } from './runtime/codec.js'
import { Entries } from './runtime/kinds.js'

// FNV-1a of bytes, 32 bits, from the sum of those before them.
const FNV = 0x811c9dc5
const fnv = (sum, bytes) => {
  for (let at = 0; at < bytes.length; at++) sum = Math.imul(sum ^ bytes[at], 0x01000193) >>> 0
  return sum
}
// The values a window holds, as one number: each name in its order with the bytes of its value.
const digest = (env) => {
  const utf8 = new TextEncoder()
  let sum = FNV
  for (const name of [...env.keys()].sort()) {
    sum = fnv(fnv(fnv(fnv(sum, utf8.encode(name)), [0]), encode(env.get(name))), [0xff])
  }
  return sum
}
// Bytes as they are written beside a step: each of them, or of more than so many how many there are and one number
// of them all.
const LONG = 4096
const brief = (bytes) =>
  bytes.length <= LONG ? hex(bytes) : `${bytes.length} bytes, ${fnv(FNV, bytes).toString(16).padStart(8, '0')}`

// What a message did, as the client says it: what only a page is told, and what only a console reads, left out.
const said = (happened) =>
  happened
    .map(([what, ...more]) => {
      switch (what) {
        case 'changed':
          return 'Changed'
        case 'snapshot':
          return 'Snapshot'
        case 'reload':
          return `Reload:${brief(more[0])}`
        case 'arrived':
          return `Arrived:${more[0]}:${more[1]}`
        case 'again':
          return 'Again'
        case 'language':
          return `Language:${more[0]}`
        case 'mistake':
          return `Mistake:${more[0]}`
        case 'focus':
          return `Focus:${more[0]}`
        case 'scroll':
          return `Scroll:${more[0]}`
        case 'download':
          return `Download:${more[0]}:${more[1]}`
        case 'answered':
          return `Answered:${more[1] === undefined}`
        case 'heard':
          return 'Heard'
        case 'log':
          return more[0] === 'info' ? null : `Log:${more[0]}`
        default:
          return null
      }
    })
    .filter((one) => one !== null)

// A value as it is written: its bytes, or, of a long text of one letter and of a list of one, how long it is.
const value = (carried) => {
  if (typeof carried === 'string') return decode(unhex(carried))
  return carried.a === undefined ? ['a'.repeat(carried.as)] : 'a'.repeat(carried.a)
}

// A window done again, with the messages of the servers by their place among them all: the first step of it that
// is apart from the client's, as lines. What follows a step that is apart is apart for that, and says no more.
const again = (window, frames) => {
  const apart = []
  // What the page before had set: its bytes, or of a long text under `made` how long it is.
  const long = () => encode(Object.assign(Object.create(null), { made: value(window.kept) }))
  const kept = typeof window.kept === 'string' ? unhex(window.kept) : long()
  // What reads the rows of a flow after what changed of them, and what reads a map or a set, is each given as the
  // page of the window's program is given it.
  const s = session(kept, window.seed, window.rows ? rowsAfter : undefined, window.entries ? entriesAfter : undefined)
  let held = new Map()
  for (const [at, [step, after]] of window.steps.entries()) {
    const [what, ...given] = step
    let gave = null
    switch (what) {
      case 'opened':
        s.opened(given[0], given[1], given[2])
        break
      case 'closed':
        gave = s.closed()
        break
      case 'visible':
        s.visible(given[0])
        break
      case 'visit':
        s.visit(given[0], given[1], given[2])
        break
      case 'receive': {
        gave = said(s.receive(frames[given[0]]))
        // What a message changed of the values is what the session says it touched, so a page draws it.
        const touched = s.takeTouched()
        const whole = gave.includes('Snapshot')
        for (const name of new Set([...held.keys(), ...s.env.keys()])) {
          if (held.get(name) !== s.env.get(name) && !touched.has(name) && !whole) {
            apart.push(`${window.name}, step ${at}: ${name} changed and the session does not say so`)
          }
        }
        break
      }
      case 'assign':
        s.assign(given[0], value(given[1]))
        break
      case 'call':
        gave = s.call(given[0], value(given[1]), given[2] ?? undefined) !== undefined
        break
      case 'go':
        s.go(given[0], value(given[1]), given[2] === null ? undefined : value(given[2]))
        break
      case 'back':
        s.back()
        break
      case 'move':
        s.moveWindow(given[0], given[1])
        break
      case 'heard':
        s.sayHeard()
        break
      default:
        throw new Error(`a step that is none: ${what}`)
    }
    held = new Map(s.env)
    const flows = Object.keys(after.flows).map((flow) => [flow, [Number(s.offset(flow)), s.ended(flow)]])
    // In the order the client's are written in, that of their names.
    const now = {
      env: digest(s.env),
      flags: [s.offline, s.arrived, s.forgotten, s.calling()],
      flows: Object.fromEntries(flows),
      gave,
      language: s.language,
      sent: s.takeSent().map(brief),
      waits: after.waits.map(([name]) => [name, s.waits(name)]),
    }
    const [mine, theirs] = [JSON.stringify(now), JSON.stringify(after)]
    if (mine !== theirs) {
      const did = JSON.stringify(step).slice(0, 200)
      const both = `here   ${mine.slice(0, 1500)}\n  client ${theirs.slice(0, 1500)}`
      apart.push(`${window.name}, step ${at}, ${did}:\n  ${both}`)
    }
    if (apart.length > 0) break
  }
  return apart
}

// What a delta leaves of what is held: the bytes of it, or nothing where it is not of what is held. And it leaves
// nothing to who was not given what reads one of its kind, rows or a map or a set, who then asks for the value whole.
const after = ([held, delta, left]) => {
  let mine
  let bare = false
  try {
    const [has, by] = [value(held), value(delta)]
    const next = applyDelta(has, by, rowsAfter, entriesAfter)
    mine = next === undefined ? null : hex(encode(next))
    const other = has instanceof Entries ? applyDelta(has, by, rowsAfter) : applyDelta(has, by, undefined, entriesAfter)
    bare = other !== undefined
  } catch (stop) {
    mine = `stopped: ${stop.message}`
  }
  const apart = mine === left ? [] : [`a delta leaves ${mine}\n  and the client ${left}\n  of ${held}\n  by ${delta}`]
  if (bare) apart.push(`a delta is read by who was given nothing to read one of its kind with\n  of ${held}`)
  return apart
}

// What deltas taken one after the other leave of a long list, each taken into what the one before it left, as the
// client took it: the rows a delta of a few of them leaves find their rows for the next (session.js, `fewAfter`).
// And each taken a second time into the rows it was taken into leaves the same, so what it kept of them to find
// rows by went with the rows it left.
const chained = ([held, steps]) => {
  try {
    let has = value(held)
    for (const [nth, [delta, left]] of steps.entries()) {
      const by = value(delta)
      const next = applyDelta(has, by, rowsAfter)
      const mine = next === undefined ? null : hex(encode(next))
      const of = `\n  and the client ${left}\n  of ${hex(encode(has))}\n  by ${delta}`
      if (mine !== left) return [`delta ${nth} of those taken one after the other leaves ${mine}${of}`]
      const again = applyDelta(has, by, rowsAfter)
      const twice = again === undefined ? null : hex(encode(again))
      if (twice !== left) return [`delta ${nth} taken a second time into the same rows leaves ${twice}${of}`]
      if (next !== undefined) has = next
    }
  } catch (stop) {
    return [`deltas taken one after the other stopped: ${stop.message}\n  of ${held}`]
  }
  return []
}

// What a delta of a few rows of a long list costs: the rows of the delta, and not the rows held. Each row held says
// when its id is read, which is how a row is found by its key: the first delta reads the rows, for what it keeps to
// find them by, and the delta after it, taken into the rows the first left, reads none of them.
const fewRead = () => {
  const read = new Set()
  const row = (id) => Object.create(null, { id: { get: () => (read.add(id), id), enumerable: true } })
  const sent = (id, said) => Object.assign(Object.create(null), { id, said })
  const delta = (fields) => Object.assign(Object.create(null), { k: 'delta', ...fields })
  const rows = Array.from({ length: 64 }, (_, id) => row(id))
  const first = applyDelta(rows, delta({ upsert: [sent(5, 'again')] }), rowsAfter)
  read.clear()
  const moved = delta({ drop: [7], upsert: [sent(100, 'new')], place: [100], at: [3] })
  const second = first && applyDelta(first, moved, rowsAfter)
  const reads = read.size
  if (!first || !second) return ['a delta of a few rows of sixty-four is not of them']
  // The row that came is at its place, the fourth, and the row sent before it is one place further for it.
  if (second.length !== 64 || second[3].said !== 'new' || second[6].said !== 'again' || second[8].id !== 8) {
    return ['two deltas of a few rows of sixty-four leave other rows than they say']
  }
  return reads === 0 ? [] : [`a delta of a few rows of sixty-four reads ${reads} of the rows it was left`]
}

// Whether two values are the same value, as the client says of them.
const alike = ([a, b, same]) => {
  if (equal(value(a), value(b)) === same) return []
  const [there, here] = same ? ['the same', 'not'] : ['not the same', 'they are']
  return [`two values are ${there} to the client, and here ${here}\n  ${a}\n  ${b}`]
}

// Whether a window may keep a text of so many letters.
const keeps = ([many, may]) => {
  if (session(new Uint8Array(), 's').keepable('a'.repeat(many)) === may) return []
  const [there, here] = may ? ['may', 'may not'] : ['may not', 'may']
  return [`a window of the client ${there} keep a text of ${many} letters, and here it ${here}`]
}

// Each thing that is apart from the client's, and how many were held to it: all of them, or until `enough` are apart.
export const sessions = ({ frames, windows, deltas, chains, pairs, sizes }, enough = Infinity) => {
  const apart = []
  const messages = frames.map(unhex)
  const held = (things, one) => {
    for (const thing of things) {
      if (apart.length >= enough) break
      apart.push(...one(thing))
    }
  }
  held(windows, (window) => again(window, messages))
  held(deltas, after)
  held(chains, chained)
  held([0], fewRead)
  held(pairs, alike)
  held(sizes, keeps)
  const steps = windows.reduce((sum, window) => sum + window.steps.length, 0)
  const taken = deltas.length + chains.reduce((sum, [, each]) => sum + each.length, 0)
  return { apart, windows: windows.length, steps, deltas: taken, pairs: pairs.length }
}
