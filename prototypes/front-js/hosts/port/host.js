// A compiled screen in the page of an application that has its own server: the case in which Skelpy Front is taken
// alone. The server here is the port of a program for Node.js (compare/<program>/node), which the pages written for
// React, for Vue, and for Svelte speak to as well, through the same socket (compare/pages/live.js). What this file
// and the page of each program do is what `given` asks of an application (docs/design/pieces.md): give the screen
// what it shows, as the values of the kinds its contract says, and be asked what it calls.
import { connect, taken } from '../../../../compare/pages/live.js'
import { open, sentence } from '../../runtime/front.js'
import { Id } from '../../runtime/kinds.js'

// An id as the port writes it, and as the screen holds it.
export const id = (uuid) => new Id(uuid.replaceAll('-', ''))
const uuid = (value) => (value instanceof Id ? value.hex.replace(/^(.{8})(.{4})(.{4})(.{4})(.{12})$/, '$1-$2-$3-$4-$5') : value)

// The rows of a list as the screen holds them, each made once: a row the port did not change is the row it was.
export function rows(make) {
  const made = new WeakMap()
  return (list) =>
    list.map((row) => {
      let held = made.get(row)
      if (!held) made.set(row, (held = make(row)))
      return held
    })
}

// The page of a program. `screenOf(within)` is the screen of the organisation the window is in; `given` says, for
// each field the port sends, the names the screen reads of it; `orders`, `place`, and `address` are the program's,
// as the three frameworks are given them; and `called`, when it is there, is told what a call answered.
export function page({ screenOf, given, orders, place, address, called }) {
  let held = {}
  const read = (fields, from) => {
    const env = {}
    for (const name of fields) Object.assign(env, given[name]?.(from[name]))
    return env
  }
  const socket = connect({
    place,
    address,
    hush: () => w.say(''),
    screen(whole, within) {
      held = whole
      w.show(screenOf(within), read(Object.keys(whole), whole), within ?? '')
    },
    patch(changes) {
      const next = taken(held, changes, orders)
      const changed = Object.keys(next).filter((name) => next[name] !== held[name])
      held = next
      w.take(read(changed, next))
    },
  })
  const went = (answer) => answer.failure && w.say(sentence('page'))
  const w = open(document.getElementById('app'), document.getElementById('says'), {
    // An effect by its own name, as a port names it, with ids as the port writes them.
    async call(name, args) {
      const answer = await socket.call(name.split('.').pop(), ...args.map(uuid))
      called?.(name, answer, socket)
      return answer
    },
    go: (_name, _args, within) => socket.go(within ? uuid(within) : null).then(went),
    back: () => history.back(),
  })
}
