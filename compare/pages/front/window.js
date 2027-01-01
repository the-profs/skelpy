// A page of a port drawn by the screens of the Skelpy program, compiled (docs/design/compiled.md): Skelpy Front with
// nothing else of Skelpy. A compiled screen reads values of Skelpy by the names its program gives them, and is told
// nothing of where they come from; the port sends its page as JSON, as it sends it to the pages of the frameworks.
// What stands between the two is here, once for the three programs, and each program says what of its page is which
// value of its screens (`shows`).
import { FORGOTTEN, Some, open } from 'built/front.js'
import { connect, sentence, taken } from '../live.js'

// A value that may be missing, which JSON says with null.
export const some = (value) => (value === null ? null : new Some(value))

// A value of a person, which the port says with null once the person asked to be forgotten: a screen shows nothing
// there, as it does on a Skelpy server.
export const forgotten = (value) => (value === null ? FORGOTTEN : value)

// A value made from one of the port's, and the same value for as long as the port's is.
export const made = (make) => {
  let from
  let held
  return (value) => (value === from ? held : (held = make((from = value))))
}

// A list of the port as the rows a screen reads: each row a record of Skelpy, with the fields `as` names made as it
// says, and the record it was for as long as the port's row is the row it was, so a screen draws again only the rows
// that changed.
export const rows = (as = {}) => {
  const lists = new WeakMap()
  const records = new WeakMap()
  const record = (row) => {
    let held = records.get(row)
    if (!held) {
      held = Object.assign(Object.create(null), row)
      for (const name in as) held[name] = as[name](row[name])
      records.set(row, held)
    }
    return held
  }
  return (list) => {
    let held = lists.get(list)
    if (!held) lists.set(list, (held = list.map(record)))
    return held
  }
}

// The window of a page. `screen(within)` is the compiled screen of where the page is, `shows(page, within)` what
// that screen reads, by name, and `done(effect, gave, go)` is told what a call gave, for what the page does then.
// `orders`, `place` and `address` are what the pages of the frameworks give their socket.
export function held({ orders, place, address, screen, shows, done = () => {} }) {
  // What the page says over itself is an element its script makes, as a component of a framework makes its own.
  const says = document.createElement('p')
  says.id = 'says'
  says.setAttribute('role', 'alert')
  document.body.append(says)
  let page = null
  let drawn = null
  let at
  const host = {
    // An effect is named to a port without its module.
    async call(name, args) {
      const answer = await socket.call(name.split('.').pop(), ...args)
      if (answer.reject !== undefined) return { refused: answer.reject }
      if (answer.failure !== undefined) return { failed: answer.failure }
      return done(name, answer.ok, socket.go)
    },
    go: (_name, _args, within = null) => socket.go(within),
    sentence: (word) => sentence({ failure: word }),
  }
  const window = open(document.getElementById('app'), host, says)
  const socket = connect({
    place,
    address,
    hush: () => (says.textContent = ''),
    // The screen of another place is drawn anew, with the focus at its start when the person came to it from
    // another; the screen the page is at, sent again, is told what it shows.
    screen(whole, within) {
      page = whole
      const module = screen(within)
      if (module === drawn && within === at) window.show(shows(page, within))
      else window.screen((drawn = module), [], shows(page, within), at !== undefined && within !== at)
      at = within
    },
    patch(changes) {
      page = taken(page, changes, orders)
      window.show(shows(page, at))
    },
  })
}
