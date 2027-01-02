// A window's session with a Skelpy server (docs/spec/protocols.md), for a page of compiled screens: what
// crates/skelpy-client/src/session.rs is for a client that is no browser, and held to it, the same bytes sent for
// the same messages (conformance/README.md, "The compiled session"). It holds what the server sent of the screen,
// what the window set and the server has not answered yet, the calls on their way with their ids, and where the
// window of each flow is. It reads each message of the server and says what happened, and writes the messages of
// the window. It opens no socket and draws nothing: a page gives it the bytes that came and sends those it wrote.

import { decode, encode, hex } from './codec.js'
import { Entries, Err, Held, Id, Money, Ok, Personal, Raw, Some, Tag, Tuple, TYPE, isRec } from './kinds.js'

// The bounds of crates/skelpy-core/src/bounds.rs a window keeps: the ids of answers said at once, the bytes of a
// message the server reads, those of a value a window may set, and those of what a window says it had set.
const HEARD_AT_ONCE = 64
const MESSAGE_BYTES = 2 << 20
const WINDOW_VALUE_MOST = 64 << 10
const KEPT_MOST = 1 << 20

const isInt = (v) => typeof v === 'number' || typeof v === 'bigint'
const textOf = (v) => (typeof v === 'string' ? v : '')
const itemsOf = (v) => (Array.isArray(v) ? v : [])
const sameBytes = (a, b) => a.length === b.length && a.every((byte, at) => byte === b[at])

// Whether two values are the same value (`Value::equal`): by what they hold, a record by its kind and its fields.
export const equal = (a, b) => {
  if (a === b) return true
  if (typeof a !== 'object' || typeof b !== 'object' || a === null || b === null) return false
  if (Array.isArray(a)) return Array.isArray(b) && a.length === b.length && a.every((held, at) => equal(held, b[at]))
  if (isRec(a)) {
    if (!isRec(b)) return false
    const names = Object.keys(a)
    const others = Object.keys(b)
    const kind = a[TYPE]
    const other = b[TYPE]
    if (names.length !== others.length || (kind ? !other || kind[0] !== other[0] || kind[1] !== other[1] : !!other)) {
      return false
    }
    return names.every((name, at) => name === others[at] && equal(a[name], b[name]))
  }
  if (a.constructor !== b.constructor) return false
  if (a instanceof Id) return a.hex === b.hex
  if (a instanceof Tag) return a.name === b.name
  if (a instanceof Money) return a.amount === b.amount && a.currency === b.currency
  if (a instanceof Some || a instanceof Ok || a instanceof Err) return equal(a.value, b.value)
  if (a instanceof Held) return a.name === b.name && equal(a.values, b.values)
  if (a instanceof Tuple) return equal(a.values, b.values)
  if (a instanceof Personal) return a.until === b.until && equal(a.who, b.who) && equal(a.value, b.value)
  if (a instanceof Entries) return a.kind === b.kind && equal(a.entries, b.entries)
  if (a instanceof Raw) return a.kind === b.kind && sameBytes(a.bytes, b.bytes)
  return false
}

// What a row answers to in a delta: its `id`, or the row itself when it has none (value/delta.rs, `Key`).
const answersTo = (row) => (isRec(row) && row.id !== undefined && row.id !== null ? row.id : row)
// A key as a text: two keys give the same one when they are the same value, and no others do.
const keyText = (v) => {
  switch (typeof v) {
    case 'string':
      return `t${v}`
    case 'number':
    case 'bigint':
      return `i${v}`
  }
  return v instanceof Id ? `#${v.hex}` : `x${hex(encode(v))}`
}

// A delta that changes no more than one row in so many is taken row by row (value/delta.rs, `FEW`), up to so many
// rows: each is looked for where it is among the others, which for more of them is more than reading every row.
const FEW = 16
const MOST = 64
// Of a list such a delta was taken into, the row of each key, by the text of the key: the list the delta leaves
// keeps it, so the next delta finds its rows as that one did. None of a list where a key comes twice.
const indexes = new WeakMap()
const indexed = (held) => {
  let index = indexes.get(held)
  if (index === undefined) {
    index = new Map()
    for (const row of held) index.set(keyText(answersTo(row)), row)
    if (index.size !== held.length) index = null
    indexes.set(held, index)
  }
  return index
}
// Rows with the row of each key of `moved` at the index `at` says for it, the first said of a place and of a row,
// and the other rows in the places left, in the order they have. `find` says where the row of a key is. Nothing
// when a key has no row or an index is none of the rows'.
const placedAt = (rows, find, moved, at) => {
  const slots = new Array(rows.length)
  const placed = new Array(rows.length).fill(false)
  for (let nth = 0; nth < moved.length && nth < at.length; nth++) {
    const row = find(keyText(moved[nth]))
    const slot = at[nth]
    if (row === undefined || typeof slot !== 'number' || slot < 0 || slot >= rows.length) return undefined
    if (slots[slot] === undefined && !placed[row]) {
      slots[slot] = [rows[row]]
      placed[row] = true
    }
  }
  const after = []
  for (let slot = 0, next = 0; slot < slots.length; slot++) {
    if (slots[slot] === undefined) {
      while (placed[next]) next++
      after.push(rows[next++])
    } else after.push(slots[slot][0])
  }
  return after
}

// The rows a window holds after a delta of a few of them, at the cost of the rows of the delta and not of the rows
// held (value/delta.rs, `apply_few`): each is found by its key, and where it is among the others by the browser.
const fewAfter = (held, index, gone, upsert, moved, at) => {
  const rows = held.slice()
  // A key said twice drops its row once.
  for (const key of new Set(gone.map(keyText))) {
    if (!index.has(key)) return undefined
    rows.splice(rows.indexOf(index.get(key)), 1)
    index.delete(key)
  }
  for (const row of upsert) {
    const key = keyText(answersTo(row))
    if (index.has(key)) rows[rows.indexOf(index.get(key))] = row
    else rows.push(row)
    index.set(key, row)
  }
  if (moved === undefined) return rows
  return placedAt(rows, (key) => (index.has(key) ? rows.indexOf(index.get(key)) : undefined), itemsOf(moved), at)
}

// The rows a window holds after a delta of them (value/delta.rs, `apply_delta`): nothing when the delta is not of
// what is held, as it drops or places a row that is not there. One of a few rows of a long list costs those rows;
// any other reads each row held once (`apply_whole`). A session is given it by the page of a program of which a
// window may hold the rows of a flow (`Program::shows_rows`): the module of any other page does not hold it, nor
// what finds and places a row above, which nothing else reads.
export const rowsAfter = (held, delta) => {
  const gone = itemsOf(delta.drop)
  const upsert = itemsOf(delta.upsert)
  const order = delta.order
  const moved = delta.place
  if (upsert.length === 0 && gone.length === 0 && order === undefined && moved === undefined) return held
  const few = gone.length + upsert.length + itemsOf(moved).length
  if (order === undefined && few <= MOST && few * FEW <= held.length) {
    const index = indexed(held)
    if (index) {
      // The index goes with the rows the delta leaves: the rows held are no more what it is of.
      indexes.delete(held)
      const rows = fewAfter(held, index, gone, upsert, moved, itemsOf(delta.at))
      if (rows) indexes.set(rows, index)
      return rows
    }
  }
  // Each key dropped, and whether a row answered to it.
  const dropped = new Map(gone.map((key) => [keyText(key), false]))
  const texts = []
  const rows = []
  for (const row of held) {
    const key = keyText(answersTo(row))
    if (dropped.has(key)) dropped.set(key, true)
    else {
      texts.push(key)
      rows.push(row)
    }
  }
  for (const found of dropped.values()) if (!found) return undefined
  // Each key's first row.
  const index = new Map()
  texts.forEach((key, at) => index.has(key) || index.set(key, at))
  for (const row of upsert) {
    const key = keyText(answersTo(row))
    const at = index.get(key)
    if (at !== undefined) rows[at] = row
    else {
      index.set(key, rows.length)
      texts.push(key)
      rows.push(row)
    }
  }
  if (order !== undefined) {
    const rank = new Map(itemsOf(order).map((key, at) => [keyText(key), at]))
    for (const key of rank.keys()) if (!index.has(key)) return undefined
    // A row the order does not name goes last, and rows keep their order among themselves.
    const ranked = texts.map((key, at) => [rank.has(key) ? rank.get(key) : Infinity, at])
    return ranked.sort((a, b) => (a[0] === b[0] ? a[1] - b[1] : a[0] - b[0])).map(([, at]) => rows[at])
  }
  return moved === undefined ? rows : placedAt(rows, (key) => index.get(key), itemsOf(moved), itemsOf(delta.at))
}

// Where a kind of key goes among the others (value/key.rs, `rank`): none for a value that is no key.
const RANKS = { 17: 2, 18: 3, 19: 4, 20: 9, 21: 10, 22: 11, 31: 12, 32: 13, 24: 14 }
const rankOf = (v) => {
  switch (typeof v) {
    case 'boolean':
      return 0
    case 'number':
    case 'bigint':
      return 1
    case 'string':
      return 5
  }
  if (v instanceof Id) return 6
  if (v instanceof Money) return 7
  if (v instanceof Tag) return 8
  if (v instanceof Held) return v.values.every(isKey) ? 8 : undefined
  if (v instanceof Tuple) return v.values.every(isKey) ? 15 : undefined
  return v instanceof Raw ? RANKS[v.kind] : undefined
}
const isKey = (v) => rankOf(v) !== undefined
const byOrder = (a, b) => (a < b ? -1 : a > b ? 1 : 0)
const byEach = (a, b) => {
  for (let at = 0; at < a.length && at < b.length; at++) {
    const differs = orderOf(a[at], b[at])
    if (differs !== 0) return differs
  }
  return a.length - b.length
}
// A whole number of so many bytes, the lowest first, with a sign or without.
const wholeOf = (bytes, signed) => {
  let n = 0n
  for (let at = bytes.length - 1; at >= 0; at--) n = (n << 8n) | BigInt(bytes[at])
  return signed ? BigInt.asIntN(bytes.length * 8, n) : n
}
const viewOf = (raw) => new DataView(raw.bytes.buffer, raw.bytes.byteOffset, raw.bytes.byteLength)
// The order of two values that are keys (value/key.rs, `compare`): below zero when the first comes first.
const orderOf = (a, b) => {
  const rank = rankOf(a)
  if (rank !== rankOf(b)) return rank - rankOf(b)
  switch (rank) {
    case 0:
      return a - b
    case 1:
    case 5:
      return byOrder(a, b)
    case 6:
      return byOrder(a.hex, b.hex)
    case 7:
      return byOrder(a.currency, b.currency) || byOrder(a.amount, b.amount)
    case 8:
      return byOrder(a.name, b.name) || byEach(a.values || [], b.values || [])
    case 15:
      return byEach(a.values, b.values)
    case 2:
      // Two of one width by their value, and else by the byte that says the width.
      if (a.bytes[0] !== b.bytes[0]) return a.bytes[0] - b.bytes[0]
      return byOrder(wholeOf(a.bytes.subarray(1), a.bytes[0] < 128), wholeOf(b.bytes.subarray(1), b.bytes[0] < 128))
    case 3: {
      // By their value: the units of each at the most digits after the point of the two.
      const most = Math.max(a.bytes[0], b.bytes[0])
      const units = (raw) => wholeOf(raw.bytes.subarray(1), true) * 10n ** BigInt(most - raw.bytes[0])
      return byOrder(units(a), units(b))
    }
    case 4:
      return byOrder(viewOf(a).getFloat64(0, true), viewOf(b).getFloat64(0, true))
    case 9:
    case 10:
      return byOrder(viewOf(a).getBigInt64(0, true), viewOf(b).getBigInt64(0, true))
    case 11:
      return viewOf(a).getInt32(0, true) - viewOf(b).getInt32(0, true)
    case 12:
      return viewOf(a).getUint32(0, true) - viewOf(b).getUint32(0, true)
    default:
      // A zone by the bytes of its name, and bytes by theirs: the first that differs, the shorter first.
      return byEach(a.bytes.subarray(4), b.bytes.subarray(4))
  }
}

// A map or a set after a delta of it (value/delta.rs, `apply_entry_delta`): the keys of `drop` gone, each entry of
// `upsert` in the place of the one of its key, or where its key goes among the others. A session is given it by the
// page of a program of which a window may hold a map or a set (`Program::shows_a_table`): the module of any other
// page does not hold it, nor the order of keys above, which nothing else reads.
export const entriesAfter = (held, delta) => {
  const entries = [...held.entries]
  const keyFrom = (value) => {
    const key = value instanceof Personal ? value.value : value
    return isKey(key) ? key : undefined
  }
  // Where a key is, or where it goes: the keys are in their order, so it is found by halves.
  const find = (key) => {
    let low = 0
    let high = entries.length
    while (low < high) {
      const middle = (low + high) >> 1
      const differs = orderOf(entries[middle][0], key)
      if (differs === 0) return [middle, true]
      if (differs < 0) low = middle + 1
      else high = middle
    }
    return [low, false]
  }
  for (const dropped of itemsOf(delta.drop)) {
    const key = keyFrom(dropped)
    if (key === undefined) return undefined
    const [at, found] = find(key)
    if (!found) return undefined
    entries.splice(at, 1)
  }
  for (const entry of itemsOf(delta.upsert)) {
    const pairs = held.kind === 26
    if (pairs && !(entry instanceof Tuple && entry.values.length === 2)) return undefined
    const key = keyFrom(pairs ? entry.values[0] : entry)
    if (key === undefined) return undefined
    const [at, found] = find(key)
    entries.splice(at, found ? 1 : 0, pairs ? [key, entry.values[1]] : [key])
  }
  return new Entries(held.kind, entries)
}

// Whether a value is a delta.
const isDelta = (value) => isRec(value) && value.k === 'delta'
// What a window holds after a delta of it (value/delta.rs, `apply_delta`): nothing when the delta is not of what is
// held, and whoever holds it asks for it whole. Rows are read by `rows` and a map or a set by `entries`, and each is
// as a delta that is not of what is held to who was given none.
export const applyDelta = (held, delta, rows, entries) => {
  if (held instanceof Entries) return entries ? entries(held, delta) : undefined
  return rows && Array.isArray(held) ? rows(held, delta) : undefined
}

// A record of a message, its fields in the order of their names, as the server reads and writes its own.
const record = (fields) => {
  const out = Object.create(null)
  for (const name of Object.keys(fields).sort()) out[name] = fields[name]
  return out
}
// Two names in the order of their characters, which is the order of their bytes.
const byPoints = (a, b) => {
  const [x, y] = [[...a], [...b]]
  for (let at = 0; at < x.length && at < y.length; at++) {
    if (x[at] !== y[at]) return x[at].codePointAt(0) - y[at].codePointAt(0)
  }
  return x.length - y.length
}
const sizeOf = (value, most) => {
  try {
    return Math.min(encode(value).length, most + 1)
  } catch {
    return most + 1
  }
}

// A session, with what a page loaded again by a new version kept of what the window had set, and a seed of its own
// for the ids of its calls, which no other window's share; and with what reads the rows of a flow after a delta of
// them (`rowsAfter`), and a map or a set (`entriesAfter`), when a window of the program may hold one.
export const session = (keptBytes, seed, rows, entries) => {
  // The window's values: its locals, its fields, its flows, and its texts.
  const env = new Map()
  let seq = 0
  let hasView = false
  let connected = false
  let hidden = false
  // What the window held was not what a patch says changed: it asked for its screen whole, and takes no patch until
  // that comes.
  let asked = false
  // The calls on their way: each its id, its effect, what it was given, the input it was typed into, and its turn.
  const pending = []
  // The names the window set, each with the turn it last did, until the server says that what it says is newer;
  // how many times the window set any, how many of those it said, and the names it set since whose value the
  // server is not told.
  const unanswered = new Map()
  let sets = 0
  let saidSets = 0
  const untold = new Set()
  // What a page loaded before this one had set, until the first screen is here.
  let before = []
  try {
    const kept = decode(keptBytes)
    if (isRec(kept)) before = Object.entries(kept)
  } catch {
    // Nothing was kept.
  }
  // The names the screen keeps for the window; of those, the ones the server reads; and those whose value is no
  // longer the one the screen starts them at, which a new connection gives them again.
  let keeps = new Set()
  let tells = new Set()
  let changed = []
  // Of a `presence`, what this window holds, where the name reads true because another window's is.
  const presence = new Map()
  let drawn = ''
  let pageVersion = ''
  let shownScreen = ''
  let shownPath = ''
  let languages = []
  // Where the person moved the window of each flow, and where the window of a flow `from end` they did not move is.
  let flows = new Map()
  const starts = new Map()
  // The moves not answered yet, each its flow's last, by its turn; how many there were; and the flows whose window
  // is known to be the last of their rows.
  const moving = new Map()
  let moves = 0
  const ends = new Set()
  // Where the person went while the server was lost, which is asked for once it is back.
  let went = null
  let typed = 0
  let calls = 0
  // The ids of the calls whose answers it heard and has not said so, and the last of those it said.
  let heard = []
  let saidHeard = []
  let sent = []
  // The names whose value a message changed, for the page to draw.
  let touched = new Set()

  // Whether a message goes: one larger than the server reads would close the connection.
  const send = (message) => {
    let bytes
    try {
      bytes = encode(message)
    } catch {
      return false
    }
    if (bytes.length > MESSAGE_BYTES) return false
    sent.push(bytes)
    return true
  }
  // What the window itself holds of a name its screen keeps.
  const held = (name) => (presence.has(name) ? presence.get(name) : env.get(name))
  // What the window holds that its screen does not start with, for a new connection or the page loaded next: what
  // the page before this one had set, but of a name the window set since, what it holds.
  const keptValue = () => {
    let size = 0
    const kept = {}
    const mine = changed.map((name) => [name, held(name)]).filter(([, value]) => value !== undefined)
    const old = before.filter(([name]) => !mine.some(([set]) => set === name))
    for (const [name, value] of [...old, ...mine]) {
      size += Math.min(sizeOf(value, KEPT_MOST), KEPT_MOST)
      if (size <= KEPT_MOST) kept[name] = value
    }
    return record(kept)
  }
  // What the window holds, said for the server to start from: what it says of those values next is newer.
  const giveKept = () => {
    const kept = keptValue()
    for (const name of [...unanswered.keys()]) if (name in kept) unanswered.delete(name)
    for (const name of [...untold]) if (name in kept) untold.delete(name)
    if (unanswered.size === 0) saidSets = sets
    return kept
  }
  // A name whose value the screen no longer starts with.
  const noteChanged = (name) => changed.includes(name) || changed.push(name)
  // A hello, and that the window has the modules of its screens. It leaves out what a server reads the same of a
  // hello that says nothing of it: a number that is zero, a flag that is not set, and a text, a list, or a record
  // that holds nothing. Where the window is it says whatever it is, since a hello that names no place asks for none.
  const hello = (said, path) => {
    const fields = { k: 'hello', modules: true }
    if (path !== undefined) fields.path = path
    for (const name of Object.keys(said)) {
      const value = said[name]
      if (value && (typeof value !== 'object' || Object.keys(value).length > 0)) fields[name] = value
    }
    send(record(fields))
  }
  // The window asks for its screen whole, where the server has it.
  const askWhole = () => {
    asked = true
    hello({ hidden, languages, kept: giveKept() })
  }
  // A message the program answers, with how many values the window set before it, when it did since it last said,
  // and which of them the server is not told; and with the answers the window heard since it last said so, while
  // there is a connection to say it over.
  const say = (fields) => {
    if (sets > saidSets) fields.set = sets
    if (untold.size > 0) fields.untold = [...untold].sort(byPoints)
    const count = connected ? Math.min(heard.length, HEARD_AT_ONCE) : 0
    if (count > 0) fields.heard = heard.slice(0, count)
    const gone = send(record(fields))
    if (gone) {
      saidSets = sets
      untold.clear()
      saidHeard.push(...heard.splice(0, count))
      saidHeard.splice(0, Math.max(0, saidHeard.length - HEARD_AT_ONCE))
    }
    return gone
  }
  const sayMove = (flow, turn) => send(record({ k: 'scroll', at: shownPath, flow, offset: s.offset(flow), turn }))
  const dispatch = (call) =>
    say({ k: 'call', id: call.id, name: call.name, args: call.args, field: call.field, gen: call.gen })
  // A move asked of the server, or once it is back when it is lost: the last one the person asked for.
  const moveTo = (message) => {
    if (s.offline) went = message
    else say(message)
  }

  // The values of a snapshot, in place of those the window had.
  const takeValues = (msg) => {
    const next = new Map(isRec(msg.env) ? Object.entries(msg.env) : [])
    const namesOf = (list) => new Set(itemsOf(list).filter((name) => typeof name === 'string'))
    keeps = namesOf(msg.keeps)
    tells = namesOf(msg.tells)
    // But for those the window set since it was made, and those it says nothing of, which are as the window holds
    // them.
    const unsaid = [...keeps].filter((name) => !next.has(name))
    for (const name of [...unanswered.keys(), ...unsaid]) {
      const mine = held(name)
      if (mine !== undefined) next.set(name, mine)
    }
    const was = new Map(env)
    env.clear()
    for (const [name, value] of next) env.set(name, value)
    for (const [name] of before) noteChanged(name)
    before = []
    // The program set some while the window was not told, as when it was hidden.
    for (const name of keeps) {
      if (was.has(name) && !(env.has(name) && equal(env.get(name), was.get(name)))) noteChanged(name)
    }
    presence.clear()
    takeOwn(msg)
  }
  // The values of a patch, but those the window set since it was made: false when what it says changed is not of
  // what the window holds.
  const takeChanges = (msg) => {
    // A patch that says nothing of what changed changed nothing, and may still say what is drawn no more.
    const news = isRec(msg.changed) ? msg.changed : record({})
    // Of these draws the patch says every row there is, so any other the window holds is drawn no more.
    for (const draw of itemsOf(msg.whole).map(textOf)) {
      const gone = (name) => name.startsWith(draw) && name[draw.length] === '=' && news[name] === undefined
      for (const name of [...env.keys()].filter(gone)) {
        env.delete(name)
        touched.add(name)
      }
      for (const name of [...flows.keys()].filter(gone)) flows.delete(name)
      for (const name of [...starts.keys()].filter(gone)) starts.delete(name)
    }
    for (const key of Object.keys(news)) {
      const value = news[key]
      if (unanswered.has(key)) continue
      presence.delete(key)
      if (keeps.has(key)) noteChanged(key)
      // The rows of a flow the window draws no more.
      if (value === null && key.includes('=')) {
        env.delete(key)
        flows.delete(key)
        starts.delete(key)
      } else if (isDelta(value)) {
        const next = env.has(key) ? applyDelta(env.get(key), value, rows, entries) : undefined
        if (next === undefined) return false
        env.set(key, next)
      } else env.set(key, value)
      touched.add(key)
      if (!moving.has(key)) ends.delete(key)
    }
    takeOwn(msg)
    return true
  }
  // Of the presences whose name reads true because another window's is, what this window holds.
  const takeOwn = (msg) => {
    if (!isRec(msg.own)) return
    for (const name of Object.keys(msg.own)) if (!unanswered.has(name)) presence.set(name, msg.own[name])
  }
  // Where the window of each flow is, as the server says it; but where the person moved one since, it is where
  // they moved it until the server answers that move.
  const takeScrolls = (msg) => {
    const placesOf = (rows) => new Map((isRec(rows) ? Object.entries(rows) : []).filter(([, at]) => isInt(at)))
    const flow = isInt(msg.turn) ? [...moving.keys()].find((name) => moving.get(name) === msg.turn) : undefined
    if (flow !== undefined) {
      moving.delete(flow)
      // Put before where it was asked to be, it is at the end of its rows.
      const askedAt = s.offset(flow)
      const told = placesOf(msg.scrolls)
      const at = told.has(flow) ? told.get(flow) : placesOf(msg.starts).get(flow)
      if (at !== undefined && at < askedAt) ends.add(flow)
      else ends.delete(flow)
    }
    const scrolls = placesOf(msg.scrolls)
    for (const name of moving.keys()) if (flows.has(name)) scrolls.set(name, flows.get(name))
    // A patch says where the last rows start of the flows the server sent rows of since the window connected: any
    // other starts where it did.
    if (msg.k === 'snap') starts.clear()
    for (const [name, at] of placesOf(msg.starts)) starts.set(name, at)
    for (const name of [...starts.keys()]) if (scrolls.has(name)) starts.delete(name)
    flows = scrolls
  }
  const view = (kind, msg, happened) => {
    if (kind === 'patch' && asked) return
    if (kind === 'snap') {
      asked = false
      if (textOf(msg.drawn)) drawn = msg.drawn
      if (textOf(msg.page)) pageVersion = msg.page
      s.view = textOf(msg.view)
      const screen = textOf(msg.screen)
      const path = textOf(msg.path)
      const where = path || screen
      // The first screen is where the page loaded, and the browser puts the focus there itself.
      if (shownPath && where !== shownPath) {
        s.arrived = true
        // At another place the window's values start again, and a form sent from the place before is gone.
        changed = []
        unanswered.clear()
        untold.clear()
        moving.clear()
        env.clear()
      }
      shownScreen = screen
      shownPath = where
      if (path) happened.push(['arrived', path, textOf(msg.nav)])
    }
    const screen = textOf(msg.screen)
    if (kind === 'patch' && shownScreen && screen && screen !== shownScreen) {
      // The server is the truth about which screen a window is on: a patch for another one asks for that one whole.
      askWhole()
      return
    }
    if (isInt(msg.seq)) seq = msg.seq
    if (isInt(msg.set)) for (const [name, turn] of [...unanswered]) if (!(turn > msg.set)) unanswered.delete(name)
    if (kind === 'snap') {
      takeValues(msg)
      hasView = true
      happened.push(['snapshot', screen])
    } else if (!takeChanges(msg)) {
      const asks = 'skelpy: a patch was not of what the window holds, and it asks for its screen whole'
      happened.push(['log', 'warn', asks])
      askWhole()
      return
    }
    // The texts of the window's language, sent when it opens and when its language changes.
    if (isRec(msg.texts)) {
      for (const key of Object.keys(msg.texts)) {
        env.set(key, msg.texts[key])
        touched.add(key)
      }
    }
    if (typeof msg.language === 'string' && msg.language !== s.language) {
      s.language = msg.language
      happened.push(['language', s.language])
    }
    // A frame that says nothing of what is open has none open, and one that says nothing of the person being
    // forgotten is of a person who is not.
    s.open = new Set(itemsOf(msg.open).filter((name) => typeof name === 'string'))
    s.forgotten = msg.forgotten === true
    takeScrolls(msg)
    happened.push(['changed'])
  }
  const tell = (msg, happened) => {
    const arg = textOf(msg.arg)
    if (msg.op === 'focus') {
      // The program said where the focus goes, so a place the window came to does not move it.
      s.arrived = false
      happened.push(['focus', arg])
    } else if (msg.op === 'scroll') happened.push(['scroll', arg === 'bottom'])
    else if (msg.op === 'download') {
      // The name is `arg` and the text of the file is the one argument.
      happened.push(['download', arg || 'download', textOf(itemsOf(msg.args)[0])])
    }
  }

  const s = {
    env,
    // The window lost the server.
    offline: false,
    // The language of the page, by its tag: that of its texts, or the program's.
    language: '',
    // The window came to another place: the next paint puts the focus at its start.
    arrived: false,
    // The person the window is for was forgotten.
    forgotten: false,
    // The effects whose messages this person sent are not all delivered yet.
    open: new Set(),
    // The version of the module of the screen the window was last sent whole, which a server that serves compiled
    // screens says: the module is at an address of its own, so a browser keeps it for as long as it is that one.
    view: '',
    // The messages for the server since they were last taken, each its bytes.
    takeSent() {
      const out = sent
      sent = []
      return out
    },
    // The names whose value changed since they were last taken.
    takeTouched() {
      const out = touched
      touched = new Set()
      return out
    },
    // Whether a value is one a window may keep, by its size: the server closes a window that sets a larger one.
    keepable: (value) => sizeOf(value, WINDOW_VALUE_MOST) <= WINDOW_VALUE_MOST,
    // Whether any call is on its way.
    calling: () => pending.length > 0,
    // Whether a call of an effect is on its way, or the messages this person sent by it are not all delivered yet.
    waits: (name) => pending.some((call) => call.name === name) || s.open.has(name),
    // What the window holds that its screen does not start with, as bytes, for the page loaded next.
    kept: () => encode(keptValue()),
    // The connection opened: the window says where it is, whether it is hidden, which languages its person prefers,
    // what it set, where it moved each flow, and the version of what it drew, and sends again the moves and the
    // calls that were not answered, and then where the person went meanwhile.
    opened(path, trail, preferred) {
      s.offline = false
      connected = true
      languages = [...preferred]
      // What it said it heard is said again, to a server that may be another since.
      heard = [...saidHeard, ...heard]
      saidHeard = []
      const kept = giveKept()
      const scrolls = record(Object.fromEntries(flows))
      const base = hasView && !asked
      const trailed = [...trail]
      hello({ seq, base, hidden, trail: trailed, languages, kept, scrolls, drawn, page: pageVersion }, path)
      // The rows of a move the server did not answer are not here, whether or not it was told of it.
      for (const [flow, turn] of [...moving].sort((a, b) => a[1] - b[1])) sayMove(flow, turn)
      for (const call of [...pending]) dispatch(call)
      if (went) {
        const message = went
        went = null
        say(message)
      }
      // What it heard as the connection was lost, when nothing above said it.
      s.sayHeard()
    },
    // The connection closed: whether the window is to say so, the first time.
    closed() {
      connected = false
      const first = !s.offline
      s.offline = true
      return first
    },
    // The window is hidden, or shown again: said now, or, while there is no connection, once there is one.
    visible(showing) {
      hidden = !showing
      if (!connected) return
      // A page that is hidden may never say another thing: it says what it heard now.
      s.sayHeard()
      send(record(showing ? { k: 'resume', seq } : { k: 'suspend' }))
    },
    // The person moved through the history to an address the server is asked for.
    visit(path, trail, back) {
      say({ k: 'visit', path, trail: [...trail], back })
    },
    // A message of the server, and what it did: `changed`, `snapshot` and the screen, `reload` and the bytes to
    // keep, `arrived` with the address and how, `again`, `language`, `mistake`, `focus`, `scroll`, `download`,
    // `answered` with the call and how it was refused or failed, `heard`, `stays`, and `log`.
    receive(bytes) {
      const happened = []
      let msg
      try {
        msg = decode(bytes)
      } catch {
        return [['log', 'error', 'skelpy: a message of the server did not read']]
      }
      if (!isRec(msg)) return happened
      const kind = textOf(msg.k)
      if (kind === 'reload') happened.push(['reload', s.kept()])
      else if (kind === 'again') happened.push(['again'])
      else if (kind === 'mistake') happened.push(['mistake', textOf(msg.said)])
      else if (kind === 'snap' || kind === 'patch') view(kind, msg, happened)
      else if (kind === 'tell') tell(msg, happened)
      else if (kind === 'ok' || kind === 'fail') {
        const id = textOf(msg.id)
        // Answered, a call is never sent again, also one a newer call of its input overtook here meanwhile.
        if (id) {
          heard.push(id)
          happened.push(['heard'])
        }
        const at = pending.findIndex((call) => call.id === id)
        if (at >= 0) {
          const [done] = pending.splice(at, 1)
          // What the effect gives as its `err`, what the program says as it refuses, or the word a call fails with.
          const why = msg.err !== undefined ? msg.err : msg.reject
          const failed = why !== undefined ? { refused: why } : { failed: textOf(msg.failure) }
          const answer = kind === 'ok' ? undefined : failed
          happened.push(['answered', done, answer])
        }
        happened.push(['changed'])
      } else if (kind === 'stays') happened.push(['stays'], ['changed'])
      return happened
    },
    // Where the window of a flow is.
    offset: (flow) => (flows.has(flow) ? flows.get(flow) : starts.has(flow) ? starts.get(flow) : 0),
    // Whether the window of a flow is known to show the last of its rows, so it moves no further down.
    ended: (flow) => ends.has(flow),
    // The window of a flow moved by the person: the server is told, and sends the rows there.
    moveWindow(flow, next) {
      const offset = next > 0 ? next : 0
      if (offset === s.offset(flow)) return
      flows.set(flow, offset)
      moves += 1
      moving.set(flow, moves)
      if (connected) sayMove(flow, moves)
    },
    // A value the window sets, and the window's until the server answers what it said since: what the server says
    // of the value before then is older, and is not taken. The server is told one that it reads, and not again of
    // one the window holds already.
    assign(name, value) {
      const mine = held(name)
      if (mine !== undefined && equal(mine, value)) return
      presence.delete(name)
      env.set(name, value)
      sets += 1
      unanswered.set(name, sets)
      noteChanged(name)
      // One of a screen that is not here yet is said too, as the window does not know if the server reads it.
      if (tells.has(name) || !keeps.has(name)) say({ k: 'assign', at: shownPath, name, value })
      else untold.add(name)
    },
    // The answers the window heard, said by themselves: when a moment passed since it heard one and it said nothing
    // that carried them, and before it may say nothing more.
    sayHeard() {
      while (connected && heard.length > 0) if (!say({ k: 'heard' })) break
    },
    // A call of an effect with what it is given: `live` names the input it is typed into, whose newer call
    // overtakes it. The call that went, with its id, and nothing of one whose message is more than the server
    // reads, which fails here as the server would fail it.
    call(name, args, live) {
      if (!name) return undefined
      const input = live || ''
      if (input) {
        const older = pending.findIndex((call) => call.field === input)
        if (older >= 0) pending.splice(older, 1)
      }
      const gen = input ? ++typed : 0
      // An id used once: the window's seed, which no other window's share, and how many calls it made.
      calls += 1
      const call = { id: `${seed}-${calls}`, name, args, field: input, gen }
      if (!dispatch(call)) return undefined
      pending.push(call)
      return call
    },
    // `go` to a screen, with what it is opened with and where it opens.
    go(name, args, within) {
      moveTo(within === undefined ? { k: 'go', name, args } : { k: 'go', name, args, in: within })
    },
    // `back`.
    back() {
      moveTo({ k: 'back' })
    },
  }
  return s
}
