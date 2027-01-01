// The connection of compiled screens to a Skelpy server: the window protocol (docs/spec/protocols.md, "What a window
// sends" and "What a window is sent") said by a page that holds no engine. It says hello, is sent its screen whole and
// then what changed, keeps the rows of each flow by their keys, says the calls and the moves of its person, and keeps
// the browser's address and history with where the server says the window is. What it does not do is said where it
// would: a prototype says so and stops, where the window of today goes on.
import { decode, encode } from './codec.js'
import { open, sentence } from './front.js'
import { Id } from './kinds.js'

const LIVE = '/live'
const TRAIL_MAX = 64
const HEARD_AT_ONCE = 64

// What a row answers to: its `id`, or the row itself when it has none, as a text a Map keeps it by.
const keyed = (key) => {
  if (typeof key === 'string') return `s${key}`
  if (typeof key === 'number' || typeof key === 'bigint') return `n${key}`
  if (key instanceof Id) return `i${key.hex}`
  let text = 'x'
  for (const byte of encode(key)) text += byte.toString(16).padStart(2, '0')
  return text
}
const record = (value) => value !== null && typeof value === 'object' && (value.constructor === Object || value.constructor === undefined)
const keyOf = (row) => keyed(record(row) && row.id !== undefined && row.id !== null ? row.id : row)
const isDelta = (value) => record(value) && value.k === 'delta'

// The rows a window holds after a delta (crates/skelpy-core/src/value/delta.rs, `apply_delta`): nothing when the delta
// is not of what is held, and the window asks for its screen whole. A row the delta does not say is the row it was.
function applied(held, delta) {
  if (!Array.isArray(held)) return undefined
  const { drop = [], upsert = [], order, place } = delta
  if (!drop.length && !upsert.length && order === undefined && place === undefined) return held
  const dropped = new Map(drop.map((key) => [keyed(key), false]))
  const keys = []
  const rows = []
  for (const row of held) {
    const key = keyOf(row)
    if (dropped.size && dropped.has(key)) dropped.set(key, true)
    else {
      keys.push(key)
      rows.push(row)
    }
  }
  for (const found of dropped.values()) if (!found) return undefined
  const index = new Map()
  for (let at = 0; at < keys.length; at++) if (!index.has(keys[at])) index.set(keys[at], at)
  for (const row of upsert) {
    const key = keyOf(row)
    const at = index.get(key)
    if (at !== undefined) rows[at] = row
    else {
      index.set(key, rows.length)
      keys.push(key)
      rows.push(row)
    }
  }
  if (order !== undefined) {
    const rank = new Map(order.map((key, at) => [keyed(key), at]))
    for (const key of rank.keys()) if (!index.has(key)) return undefined
    const ranked = keys.map((key, at) => [rank.get(key) ?? Infinity, at])
    return ranked.sort((one, other) => one[0] - other[0] || one[1] - other[1]).map(([, at]) => rows[at])
  }
  if (place !== undefined) {
    const at = delta.at ?? []
    const slots = new Array(rows.length)
    const placed = new Array(rows.length).fill(false)
    for (let n = 0; n < place.length && n < at.length; n++) {
      const row = index.get(keyed(place[n]))
      const where = at[n]
      if (row === undefined || !Number.isInteger(where) || where < 0 || where >= slots.length) return undefined
      if (slots[where] === undefined && !placed[row]) {
        slots[where] = rows[row]
        placed[row] = true
      }
    }
    const others = rows.filter((_, n) => !placed[n])
    let next = 0
    return Array.from(slots, (slot) => slot ?? others[next++])
  }
  return rows
}

// The window's address and the browser's history, as the page of today keeps them (crates/skelpy-web/js/runtime.js):
// the server says where the window is and how it got there, and the browser's back and forward ask the server for the
// screen they come to.
function addresses() {
  const kept = (state) => {
    const entry = state?.skelpy
    if (entry && Number.isInteger(entry.depth) && Array.isArray(entry.trail) && entry.trail.every((item) => typeof item === 'string')) return { inside: 0, ...entry }
    return null
  }
  let ownBacks = 0
  let shown = location.pathname
  let at = kept(history.state) ?? { depth: 0, trail: [], inside: 0 }
  const write = (how, path, next) => {
    const url = path === location.pathname ? `${path}${location.search}${location.hash}` : path
    at = next
    const state = { ...(typeof history.state === 'object' ? history.state : {}), skelpy: next }
    if (how === 'push') history.pushState(state, '', url)
    else history.replaceState(state, '', url)
  }
  const push = (path) => write('push', path, { depth: at.depth + 1, trail: [...at.trail, location.pathname].slice(-TRAIL_MAX), inside: 0 })
  write('replace', shown, at)
  return {
    hello: () => ({ path: location.pathname, trail: at.trail }),
    arrived(path, how) {
      shown = path
      if (how === 'push' && path !== location.pathname) push(path)
      else if (how === 'back' && at.depth > 0) {
        ownBacks++
        history.go(-(at.inside + 1))
      } else if (how === 'back') write('replace', path, { depth: 0, trail: [], inside: at.inside })
      else if (how === 'restore') push(path)
      else if (path !== location.pathname) write('replace', path, at)
    },
    within() {
      if (!kept(history.state) && location.pathname === shown) write('replace', shown, { ...at, inside: at.inside + 1 })
    },
    popped(state) {
      const next = kept(state) ?? { depth: 0, trail: [], inside: 0 }
      const before = at
      at = next
      if (ownBacks > 0) {
        ownBacks--
        if (location.pathname !== shown) write('replace', shown, next)
        return null
      }
      if (next.depth === before.depth && location.pathname === shown) return null
      return { path: location.pathname, trail: next.trail, back: next.depth < before.depth }
    },
  }
}

// A window on `app` of the Skelpy server the page came from, which draws the compiled screen of each name of
// `screens`.
export function live(app, says, screens) {
  const address = addresses()
  let seed = ''
  for (const byte of crypto.getRandomValues(new Uint8Array(16))) seed += byte.toString(16).padStart(2, '0')
  let socket
  let connected = false
  let failures = 0
  // The last commit the window was sent, whether it asked for its screen whole, and the versions it was drawn with.
  let seq = 0
  let asked = false
  let viewed = false
  let drawn = ''
  let version = ''
  let screen = ''
  let place = ''
  let keeps = new Set()
  let tells = new Set()
  // The values the window set: how many, how many the server was told of, which it is not told, which are the
  // window's until a frame says their turn, and which are no longer as the screen starts them.
  let sets = 0
  let saidSets = 0
  const untold = new Set()
  const unanswered = new Map()
  const changed = new Set()
  // The calls on their way, the answers heard and not said so yet, and where the person went while the server was lost.
  let made = 0
  const out = new Map()
  const heard = []
  const saidHeard = []
  let went
  let hearing

  const send = (message) => {
    if (connected) socket.send(encode(message))
  }
  // A message the program answers, with how many values the window set before it and the answers it heard.
  const say = (message) => {
    if (sets > saidSets) message.set = sets
    if (untold.size) message.untold = [...untold].sort()
    const many = connected ? Math.min(heard.length, HEARD_AT_ONCE) : 0
    if (many) message.heard = heard.slice(0, many)
    send(message)
    saidSets = sets
    untold.clear()
    saidHeard.push(...heard.splice(0, many))
    saidHeard.splice(0, Math.max(0, saidHeard.length - HEARD_AT_ONCE))
  }
  const sayHeard = () => {
    while (connected && heard.length) say({ k: 'heard' })
  }
  // What the window holds that its screen does not start with, for the server to start from.
  const giveKept = () => {
    const kept = {}
    for (const name of changed) {
      if (!(name in w.e)) continue
      kept[name] = w.e[name]
      unanswered.delete(name)
      untold.delete(name)
    }
    if (!unanswered.size) saidSets = sets
    return kept
  }
  const askWhole = () => {
    asked = true
    send({ k: 'hello', seq: 0, base: false, hidden: document.hidden, languages: [...navigator.languages], kept: giveKept() })
  }
  const move = (message) => {
    if (connected) say(message)
    else went = message
  }

  const w = open(app, says, {
    call: (name, args) =>
      new Promise((answer) => {
        made += 1
        const message = { k: 'call', id: `${seed}-${made}`, name, args, field: '', gen: 0 }
        out.set(message.id, { message, answer })
        say({ ...message })
      }),
    go: (name, args, within) => move(within === undefined || within === null ? { k: 'go', name, args } : { k: 'go', name, args, in: within }),
    back: () => move({ k: 'back' }),
    // A value the window sets is its own until the server answers what it said since; the server is told one it reads.
    set(name, value) {
      sets += 1
      unanswered.set(name, sets)
      changed.add(name)
      if (tells.has(name) || !keeps.has(name)) say({ k: 'assign', at: place, name, value })
      else untold.add(name)
    },
  })

  function view(msg) {
    const whole = msg.k === 'snap'
    if (!whole && asked) return
    let moved = false
    if (whole) {
      asked = false
      if (msg.drawn) drawn = msg.drawn
      if (msg.page) version = msg.page
      const at = msg.path || msg.screen
      moved = place !== '' && at !== place
      if (moved) {
        changed.clear()
        unanswered.clear()
        untold.clear()
      }
      screen = msg.screen
      place = at
      if (msg.path) address.arrived(msg.path, msg.nav ?? '')
    } else if (screen && msg.screen && msg.screen !== screen) return askWhole()
    if (typeof msg.seq === 'number') seq = msg.seq
    if (typeof msg.set === 'number') for (const [name, turn] of unanswered) if (turn <= msg.set) unanswered.delete(name)
    if (whole) {
      keeps = new Set(msg.keeps ?? [])
      tells = new Set(msg.tells ?? [])
      const env = {}
      for (const name in msg.env) if (!unanswered.has(name)) env[name] = msg.env[name]
      const compiled = screens[screen]
      if (!compiled) throw new Error(`the screen ${screen} is not compiled: it needs the engine`)
      viewed = true
      w.show(compiled, env, place)
    } else if (msg.changed) {
      const next = {}
      for (const name in msg.changed) {
        if (unanswered.has(name)) continue
        const value = msg.changed[name]
        if (keeps.has(name)) changed.add(name)
        if (isDelta(value)) {
          const rows = applied(w.e[name], value)
          if (rows === undefined) return askWhole()
          next[name] = rows
        } else next[name] = value
      }
      w.take(next)
    }
    if (msg.stays) w.say(sentence('page'))
  }

  function received(data) {
    const msg = decode(new Uint8Array(data))
    switch (msg.k) {
      case 'snap':
      case 'patch':
        return view(msg)
      case 'ok':
      case 'fail': {
        if (msg.id) {
          heard.push(msg.id)
          // Said by themselves a second after, when nothing the window said since carried them.
          clearTimeout(hearing)
          hearing = setTimeout(sayHeard, 1000)
        }
        const call = out.get(msg.id)
        if (!call) return
        out.delete(msg.id)
        if (msg.k === 'ok') return call.answer({ ok: null })
        return call.answer('err' in msg ? { err: msg.err } : 'reject' in msg ? { reject: msg.reject } : { failure: msg.failure })
      }
      case 'stays':
        return w.say(sentence('page'))
      case 'reload':
        return location.reload()
      case 'tell':
        throw new Error(`a gesture an effect tells the window, ${msg.op}, needs the engine`)
    }
  }

  function opened() {
    failures = 0
    connected = true
    heard.unshift(...saidHeard.splice(0))
    const at = address.hello()
    send({
      k: 'hello',
      seq,
      base: viewed && !asked,
      hidden: document.hidden,
      path: at.path,
      trail: at.trail,
      languages: [...navigator.languages],
      kept: giveKept(),
      scrolls: {},
      drawn,
      page: version,
    })
    for (const { message } of out.values()) say({ ...message })
    if (went) say(went)
    went = undefined
    sayHeard()
  }
  // The socket is opened again when it closes: the wait doubles with each failure, from 200 ms up to 5 s.
  function closed() {
    connected = false
    const wait = Math.min(200 * 2 ** Math.min(failures++, 10), 5000)
    setTimeout(attach, Math.round(wait + Math.random() * 200))
  }
  function attach() {
    socket = new WebSocket(`${location.protocol === 'https:' ? 'wss' : 'ws'}://${location.host}${LIVE}`)
    socket.binaryType = 'arraybuffer'
    socket.onopen = opened
    socket.onmessage = (event) => received(event.data)
    socket.onclose = closed
  }
  attach()

  addEventListener('popstate', () => {
    address.within()
    const visit = address.popped(history.state)
    if (visit) move({ k: 'visit', path: visit.path, trail: visit.trail, back: visit.back })
  })
  addEventListener('hashchange', () => address.within())
  document.addEventListener('visibilitychange', () => {
    if (!connected) return
    sayHeard()
    send(document.hidden ? { k: 'suspend' } : { k: 'resume', seq })
  })
  return w
}
