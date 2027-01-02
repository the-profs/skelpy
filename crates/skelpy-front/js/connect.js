// A window of compiled screens on a Skelpy server (docs/design/compiled.md, "Alone, and with a Skelpy server"): the
// host of `open` (front.js) that a server is. It gives the session (session.js) a socket, opened again when it is
// lost, the history of the browser, the modules of the screens as the server names them, and what a page keeps for
// the one loaded after it; and it gives the window what the session holds, and the session what a person does. The
// rules of the protocol are the session's, and those of a drawn screen the window's: what is here is what only a
// page of a browser can do, as crates/skelpy-web/js/runtime.js does it for the window of today.

import { open } from './front.js'
import { session } from './session.js'

// Where the modules of the screens are, how many addresses before its own a window says, and where a page keeps for
// the one loaded next what its window had set.
const SCREENS = '/screens/'
const TRAIL_MOST = 64
const KEPT_KEY = 'skelpy.kept'

// The window's address and the browser's history. The server says where the window is, with the address of its
// screen, and how it got there; the browser keeps each address with the ones before it, so a reload or a link opens
// the same screen, and the browser's back and forward ask the server for the screen they come to. `back` in a
// screen goes back in the browser's history as well, so the two never part.
const places = () => {
  // What the browser keeps with an address: how many places are before it, their addresses, and how many times
  // since the window came there a link to a part of the page, `#x`, was followed, which is the same place.
  const kept = (state) => {
    const entry = state?.skelpy
    const whole = entry && Number.isInteger(entry.depth) && Array.isArray(entry.trail)
    return whole && entry.trail.every((item) => typeof item === 'string') ? { inside: 0, ...entry } : null
  }
  // Backs the window made itself, after the server took it back: their moves of the browser are not visits.
  let ownBacks = 0
  let here = location.pathname
  // Where the browser is, so a move through the history is known as back or not, and as another place or not.
  let at = kept(history.state) || { depth: 0, trail: [], inside: 0 }
  const write = (push, path, next) => {
    // The address keeps what follows it, as `?` and `#`, only while it is the same screen's.
    const url = path === location.pathname ? path + location.search + location.hash : path
    at = next
    const state = { ...(typeof history.state === 'object' ? history.state : {}), skelpy: next }
    if (push) history.pushState(state, '', url)
    else history.replaceState(state, '', url)
  }
  const further = (path) => {
    const trail = [...at.trail, location.pathname].slice(-TRAIL_MOST)
    write(true, path, { depth: at.depth + 1, trail, inside: 0 })
  }
  // A page opened fresh has nothing kept with its address yet.
  write(false, here, at)
  return {
    hello: () => [location.pathname, at.trail],
    arrived(path, how) {
      here = path
      if (how === 'push') further(path)
      else if (how === 'back' && at.depth > 0) {
        ownBacks++
        history.go(-(at.inside + 1))
      } else if (how === 'back') write(false, path, { depth: 0, trail: [], inside: at.inside })
      // The back the server refused: the address left is written again after the one the browser went to.
      else if (how === 'restore') further(path)
      else if (path !== location.pathname) write(false, path, at)
    },
    // A link to a part of the page was followed: the browser wrote its address after the one it was at.
    within() {
      if (!kept(history.state) && location.pathname === here) write(false, here, { ...at, inside: at.inside + 1 })
    },
    // The browser moved through its history: the place the server is asked for, or nothing.
    moved() {
      const next = kept(history.state) || { depth: 0, trail: [], inside: 0 }
      const before = at
      at = next
      if (ownBacks > 0) {
        ownBacks--
        // The server is where the window is; an address the browser kept otherwise is put right.
        if (location.pathname !== here) write(false, here, next)
        return null
      }
      // Between the parts of one page, nothing is asked: the browser moves to the part itself.
      if (next.depth === before.depth && location.pathname === here) return null
      return [location.pathname, next.trail, next.depth < before.depth]
    },
  }
}

// What the window had set, kept in the browser's session for the page that loads next; a browser that keeps nothing
// loses it, and the page starts as a new one does.
const keepFor = (bytes) => {
  try {
    sessionStorage.setItem(KEPT_KEY, btoa(String.fromCharCode(...bytes)))
  } catch {
    // Nothing is kept.
  }
}
const takeKept = () => {
  try {
    const held = sessionStorage.getItem(KEPT_KEY)
    sessionStorage.removeItem(KEPT_KEY)
    return held ? Uint8Array.from(atob(held), (letter) => letter.charCodeAt(0)) : new Uint8Array()
  } catch {
    return new Uint8Array()
  }
}

// A file the program gives the person: the name, and the text of the file.
const saveFile = (name, body) => {
  const link = document.createElement('a')
  const url = URL.createObjectURL(new Blob([body], { type: 'text/plain;charset=utf-8' }))
  link.download = name
  link.href = url
  document.body.append(link)
  link.click()
  link.remove()
  setTimeout(() => URL.revokeObjectURL(url), 0)
}

// The control of a screen that is bound to the value of a name.
const boundTo = (app, name) => {
  for (const control of app.querySelectorAll('input, textarea, select')) if (control.$of === name) return control
  return null
}

// The window of a page of a Skelpy server, in `app`, which says over the page in `says`; `says` names where the
// sentences Skelpy says of its own are, in each language. `live` is the socket of the window, which the page opened
// as it was read, before this module was there, and which kept what it was told meanwhile, in `came`. `rows` reads
// the rows of a flow after what changed of them, and `entries` a map or a set (`rowsAfter` and `entriesAfter`, in
// session.js), each in the page of a program that shows one.
export const connect = (app, says, live, rows, entries) => {
  // A seed of its own for the ids of its calls, and what a page loaded again kept for it.
  const seed = [...crypto.getRandomValues(new Uint8Array(16))].map((byte) => byte.toString(16).padStart(2, '0'))
  const s = session(takeKept(), seed.join(''), rows, entries)
  const at = places()
  let socket = null
  let failures = 0
  // The module of the screen that is drawn, by its address; and the page opened on a part of itself, which is not
  // there before the first screen is.
  let drawn = ''
  let landing = location.hash !== ''
  // The calls on their way, each with what answers it; the inputs a call was typed into, by their names; and the
  // effects whose messages are not all delivered, as the window was last told.
  const answers = new WeakMap()
  const typed = new WeakMap()
  let inputs = 0
  let waits = s.open
  let hearing = 0
  // The sentences Skelpy says of its own (skelpy_core::sentences), by their words, in the language of the page: those
  // of each language are at an address of their own, which the server chooses by the first part of the tag. They are
  // asked for a moment after the first screen is drawn, so that they are there when the server is not, and when a
  // sentence is said before that.
  let said = null
  let spoken = null
  let asked = null
  const sentences = () => {
    const first = s.language.split('-')[0].toLowerCase()
    const tag = /^[a-z]{2,8}$/.test(first) ? first : 'any'
    if (spoken !== tag) {
      spoken = tag
      // Sentences that do not come leave the words as they are, and are asked for again the next time; those of a
      // language the page is no more in are not taken.
      const came = (from) => spoken === tag && (said = from)
      asked = fetch(`${says.dataset.from}${tag}.json`)
        .then((got) => (got.ok ? got.json() : Promise.reject()))
        .then(came, () => (spoken = null))
    }
    return asked
  }
  // A word that has no sentence, as one of a newer server, is said as a call that cannot be done.
  const sentence = (word) => (said ? said[word] || said.unavailable : word)

  const flush = () => {
    for (const bytes of s.takeSent()) if (socket) socket.send(bytes)
  }
  const host = {
    // A call, which answers once the server did: a call typed into an input is named by it, so a newer one of the
    // same input overtakes it.
    call(name, args, input) {
      if (input && !typed.has(input)) typed.set(input, `input-${++inputs}`)
      const call = s.call(name, args, input ? typed.get(input) : undefined)
      flush()
      // One whose message is more than the server reads fails here, as the server would fail it.
      if (!call) return sentences().then(() => ({ failed: 'unavailable' }))
      return new Promise((done) => answers.set(call, done))
    },
    go(name, args, within) {
      s.go(name, args, within)
      flush()
    },
    back() {
      s.back()
      flush()
    },
    // A value the window keeps: not one larger than a window may set, which the server would close the window for.
    set(name, value) {
      if (!s.keepable(value)) {
        console.error(`skelpy: ${name} is not set: it would hold more than a window keeps`)
        return false
      }
      s.assign(name, value)
      flush()
      return true
    },
    sentence,
    waits: (name) => s.open.has(name),
  }
  const w = open(app, host, says)

  const hello = () => {
    const [path, trail] = at.hello()
    s.opened(path, trail, [...navigator.languages])
    flush()
  }
  // What the session holds, by name, for the window: all of it, or the names a message touched.
  const held = (names) => {
    const values = {}
    for (const name of names) values[name] = s.env.get(name)
    return values
  }
  // A message of the server, and what the page does of it. A screen the server names is the module at the address
  // it gives, fetched the first time: what comes after waits for it, so every message is taken in its order.
  const received = async (bytes) => {
    const happened = s.receive(bytes)
    const touched = s.takeTouched()
    flush()
    let whole = null
    let changed = false
    let focused = null
    const answered = []
    for (const [what, first, second] of happened) {
      if (what === 'snapshot') whole = first
      else if (what === 'changed') changed = true
      else if (what === 'arrived') at.arrived(first, second)
      else if (what === 'answered') answered.push([first, second])
      else if (what === 'focus') focused = first
      else if (what === 'heard') {
        // The window says which answers it heard with the next thing it says. When it says nothing for a second,
        // it says so by itself: one small message after the last of a burst of calls.
        hearing ||= setTimeout(() => {
          hearing = 0
          s.sayHeard()
          flush()
        }, 1000)
      } else if (what === 'language') {
        document.documentElement.lang = first
        if (spoken !== null) sentences()
      } else if (what === 'download') saveFile(first, second)
      else if (what === 'again') hello()
      else if (what === 'stays') answered.push([null, { failed: 'page' }])
      else if (what === 'log') console[first](second)
      else if (what === 'reload') {
        keepFor(first)
        return location.reload()
      }
    }
    if (whole !== null) {
      // The module of the screen is at an address of its own for each version of it, which the server says: it is
      // fetched once, and a screen that is the one drawn, where the window was, is given its values and not drawn
      // again. What comes from the server after waits, so every message is taken in its order.
      const address = `${SCREENS}${whole}.${s.view}.js`
      const module = await import(address)
      if (address === drawn && !s.arrived) w.show(held(s.env.keys()))
      else {
        // A screen drawn again where the window was, as a new version of it is, keeps the focus on the control of
        // the same value, with what was chosen of its text.
        const focused = !s.arrived && drawn && app.contains(document.activeElement) ? document.activeElement : null
        const chose = focused && 'selectionStart' in focused ? [focused.selectionStart, focused.selectionEnd] : null
        w.screen(module, [], held(s.env.keys()), s.arrived)
        const again = focused && focused.$of !== undefined ? boundTo(app, focused.$of) : null
        if (again) {
          again.focus({ preventScroll: true })
          try {
            if (chose) again.setSelectionRange(chose[0], chose[1])
          } catch {
            // A control that has no text to choose of, as a date.
          }
        }
        if (!drawn) setTimeout(sentences, 1000)
      }
      drawn = address
      s.arrived = false
      if (landing) {
        // The page opened on a part of itself, which was not there before the first screen was drawn.
        const part = location.hash.slice(1)
        let decoded = part
        try {
          decoded = decodeURIComponent(part)
        } catch {
          // An address that does not decode names an element as it is written, or none.
        }
        const target = document.getElementById(part) || document.getElementById(decoded)
        if (target) target.scrollIntoView()
        landing = false
      }
    } else if (changed) w.take(held(touched))
    // Whether the messages of an effect are all delivered is read again where it is no more what it was.
    if (waits !== s.open) {
      const other = [...waits, ...s.open].filter((name) => waits.has(name) !== s.open.has(name))
      if (other.length > 0) w.wake(other)
      waits = s.open
    }
    for (const [call, answer] of answered) {
      // A word a call failed with is said as a sentence, which is fetched before the answer is given.
      if (answer && 'failed' in answer) await sentences()
      if (call) answers.get(call)?.(answer)
      else w.say(sentence(answer.failed))
    }
    // The program said where the focus goes: the control bound to the value of that name.
    if (focused !== null) boundTo(app, focused)?.focus()
  }

  // What comes from the socket is taken in its order, each thing once the one before it is done.
  let last = Promise.resolve()
  const then = (work) => {
    last = last.then(work).catch((stop) => console.error(stop))
  }
  // The socket, opened again where it was when it closes: the wait doubles with each failure, from 200 ms up to 5 s,
  // and a random part is added so that windows that lost the server together do not come back together.
  const attach = (ws) => {
    ws.binaryType = 'arraybuffer'
    ws.onopen = () =>
      then(() => {
        failures = 0
        socket = ws
        hello()
      })
    ws.onmessage = (came) => then(() => received(new Uint8Array(came.data)))
    ws.onclose = () =>
      then(() => {
        socket = null
        s.closed()
        const wait = Math.min(200 * 2 ** failures++, 5000)
        setTimeout(() => attach(new WebSocket(live.url)), Math.round(wait + Math.random() * 200))
      })
  }

  // The browser's back and forward ask the server for the screen they come to.
  addEventListener('popstate', () => {
    at.within()
    const visit = at.moved()
    if (visit) {
      s.visit(...visit)
      flush()
    }
  })
  addEventListener('hashchange', () => at.within())
  // Said while the socket is closed too: the window says it when it connects again.
  const seen = () => {
    s.visible(!document.hidden)
    flush()
  }
  document.addEventListener('visibilitychange', seen)
  seen()
  attach(live)
  // What the socket was told before this module was there, in its order.
  for (const came of live.came || []) live[`on${came.type}`](came)
  return w
}
