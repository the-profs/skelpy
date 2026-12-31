// The socket of a page of a port (compare/load/src/plain.rs says its frames), for the three frameworks alike: what
// the page is sent is given to the framework that draws it, and what it calls is answered once. How a page holds what
// it is sent is the framework's, so the two ways are here: `taken` makes a page anew and keeps each row that did not
// change, which is what React compares; `take` changes the page it is given, which is what Vue and Svelte watch.

// A list after a change: the rows of `drop` gone, each of `upsert` in the place of the row of its `id` or added, and
// the rows in the order the page shows them when one was added.
function changed(rows, { drop = [], upsert = [] }, order) {
  let next = drop.length ? rows.filter((row) => !drop.includes(row.id)) : rows.slice()
  let added = false
  for (const row of upsert) {
    const at = next.findIndex((held) => held.id === row.id)
    if (at >= 0) next[at] = row
    else added = next.push(row) > 0
  }
  if (added && order) next = next.sort(order)
  return next
}

const whole = (value) => typeof value !== 'object' || value === null || Array.isArray(value)

// The page after a patch, made anew: a value or a list that did not change is the one it was.
export function taken(page, patch, orders = {}) {
  const next = { ...page }
  for (const [name, value] of Object.entries(patch)) {
    next[name] = whole(value) ? value : (value.rows ?? changed(page[name] ?? [], value, orders[name]))
  }
  return next
}

// A patch taken into the page it is given: a row that changed is changed where it is.
export function take(page, patch, orders = {}) {
  for (const [name, value] of Object.entries(patch)) {
    if (whole(value)) page[name] = value
    else if (value.rows) page[name] = value.rows
    else {
      const rows = (page[name] ??= [])
      for (const id of value.drop ?? []) {
        const at = rows.findIndex((row) => row.id === id)
        if (at >= 0) rows.splice(at, 1)
      }
      let added = false
      for (const row of value.upsert ?? []) {
        const held = rows.find((one) => one.id === row.id)
        if (held) Object.assign(held, row)
        else added = rows.push(row) > 0
      }
      if (added && orders[name]) rows.sort(orders[name])
    }
  }
}

// What a page says to its person when a call fails with a word, as a Skelpy window does, in English.
const sentences = {
  forbidden: 'This action is not allowed.',
  unavailable: 'This cannot be done right now.',
}

// What an answer says to the person: nothing when the call was done.
export function sentence(answer) {
  if (answer.reject !== undefined) return answer.reject
  if (answer.failure !== undefined) return sentences[answer.failure] ?? sentences.unavailable
  return ''
}

// A call a form sends: once, since a gesture while it is out sends nothing, as a form of a Skelpy page. It gives
// nothing when it was not sent.
export function once(send) {
  let out = false
  return async (...args) => {
    if (out) return undefined
    out = true
    try {
      return await send(...args)
    } finally {
      out = false
    }
  }
}

// A window that came to another screen starts there, as a page that loads does and as a Skelpy window does: the
// focus is on its first heading, so a screen reader says where it is and Tab goes on from there.
export function arrived() {
  const app = document.getElementById('app')
  const at = app.querySelector('h1') ?? app.querySelector('h2, main') ?? app
  if (!at.matches('a[href], button, input, select, textarea, [tabindex]')) at.setAttribute('tabindex', '-1')
  at.focus({ preventScroll: true })
  scrollTo(0, 0)
}

// A page's socket. `screen(page, within)` is told the page whole, when the socket opens and when the page goes to
// another screen, with the organisation it is in; `patch(changes)` what changed of it. `call` gives what the server
// answered: `{ok}`, `{reject}`, the sentence the program refused it with, or `{failure}`, the word it failed with.
// `go` takes the page to the screen of an organisation, or to the first screen with none, and gives `{failure}` when
// its person is not let in. A socket that closes is opened again, later each time it closes again, and the calls it
// did not answer fail. `hush()` is told when what the page says over itself is no longer so, as a Skelpy window stops
// saying it: when its person calls or goes, and when the page comes to another screen.
//
// A page of several screens gives `place`, the organisation its address names, and `address`, the address of the
// screen of an organisation. Its address then says the screen it is at: a screen its person went to is a step of the
// browser's history, and going back or forward takes the page to the screen of the address it comes to.
export function connect({ screen, patch, hush = () => {}, place = () => null, address }) {
  const waiting = new Map()
  let socket
  let last = 0
  // The organisation of the screen the page is at, and the `go`s that are out, the oldest first, each with whether
  // where it comes is a new step of the history.
  let at = null
  const going = []
  // How many times the socket closed since it last opened.
  let closed = 0
  const addressed = (push) => {
    if (address && location.pathname !== address(at)) history[push ? 'pushState' : 'replaceState'](null, '', address(at))
  }
  const open = () => {
    const within = place()
    const scheme = location.protocol === 'https:' ? 'wss' : 'ws'
    socket = new WebSocket(`${scheme}://${location.host}/live${within ? `?in=${within}` : ''}`)
    socket.onopen = () => {
      closed = 0
    }
    socket.onmessage = ({ data }) => {
      const said = JSON.parse(data)
      if (said.screen) {
        // The screen a `go` asked for is its answer: of the oldest that is out.
        const asked = going.shift()
        const within = said.in ?? null
        if (within !== at) hush()
        at = within
        addressed(asked?.step ?? false)
        if (asked) answered(asked.id, { ok: null })
        screen(said.screen, at)
      } else if (said.patch) patch(said.patch)
      else answered(said.id, said)
    }
    socket.onclose = () => {
      for (const id of [...waiting.keys()]) answered(id, { failure: 'unavailable' })
      // Later each time, and not all the pages of a server at the same moment.
      const wait = Math.min(200 * 2 ** Math.min(closed++, 10), 5000)
      setTimeout(open, Math.round(wait + Math.random() * 200))
    }
  }
  const answered = (id, said) => {
    // A `go` answered with no screen was refused: the page is where it was, and its address says so.
    const refused = going.findIndex((one) => one.id === id)
    if (refused >= 0) {
      going.splice(refused, 1)
      addressed(false)
    }
    waiting.get(id)?.(said)
    waiting.delete(id)
  }
  // What the page says to the server, answered once: a `go` says whether where it comes is a new step.
  const say = (message, step) =>
    new Promise((answer) => {
      hush()
      if (socket.readyState !== WebSocket.OPEN) return answer({ failure: 'unavailable' })
      const id = ++last
      if (step !== undefined) going.push({ id, step })
      waiting.set(id, answer)
      socket.send(JSON.stringify({ id, ...message }))
    })
  if (address) addEventListener('popstate', () => say({ go: place() }, false))
  open()
  return {
    call: (name, ...args) => say({ call: name, args }),
    go: (within) => say({ go: within }, true),
  }
}
