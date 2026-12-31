// Evening bookings for one restaurant, as projects/booking/booking.sky says them, on Node.js with PostgreSQL.
// A window is a WebSocket: it is sent the page whole when it opens, and then what changed of what it shows.
// A call is a transaction, and is answered once PostgreSQL has it on disk.
// A row that changes has a version, and a window is sent only what is newer than what it shows.
import crypto from 'node:crypto'
import http from 'node:http'
import pg from 'pg'
import { WebSocketServer } from 'ws'
import { served } from '../../pages/serve.mjs'

const port = Number(process.env.PORT ?? 4000)
const operatorKey = process.env.OPERATOR_KEY ?? ''
const pool = new pg.Pool({ connectionString: process.env.DATABASE_URL, max: Number(process.env.POOL ?? 16) })

// What the program says to the person when it refuses a call.
class Reject extends Error {}
// A call the caller may not make.
class Forbidden extends Error {}
// A call no window of the program sends.
class Malformed extends Error {}

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/

// One transaction on a connection of the pool: committed when the work returns, rolled back when it throws.
async function transaction(work) {
  const client = await pool.connect()
  try {
    await client.query('begin')
    const done = await work(client)
    await client.query('commit')
    return done
  } catch (err) {
    await client.query('rollback')
    throw err
  } finally {
    client.release()
  }
}

// A statement PostgreSQL prepares once on a connection, by its name.
const named = (name, text) => (values) => ({ name, text, values })

// How many slots a page shows: the first by their labels.
const SHOWN = 12
const slotsShown = named('slots', `select id, label, seats_left, version from slots order by label, id limit ${SHOWN}`)
// Whether a row comes before another in a list: by a number, or by a text in the order of its characters, as the
// database sorts it, and then by its id.
function before(order, id, than, thanId) {
  const by = typeof order === 'string' ? Buffer.compare(Buffer.from(order), Buffer.from(than)) : order - than
  return by < 0 || (by === 0 && id < thanId)
}
// The slots every page shows, the last of them first to go when one comes before it.
let shown = []

const wss = new WebSocketServer({ noServer: true })
// The windows of each person, which are sent what changes of their booking.
const windows = new Map()

function send(ws, message) {
  if (ws.readyState === ws.OPEN) ws.send(JSON.stringify(message))
}

// Two calls that change one row are not always heard of in the order they were committed: so a row that changes has
// a version, and a window is sent only what is newer than what it shows. A window whose page is still being read is
// told after the page.
function tell(ws, told) {
  if (ws.waiting) return ws.waiting.push(told)
  const text = told.slot ? tellSlot(ws.shown.open_slots, told) : tellValue(ws.shown, told)
  if (text && ws.readyState === ws.OPEN) ws.send(text)
}

// A value of the page that changed: the deposit quoted, or the person's booking.
function tellValue(shown, told) {
  if (shown[told.name] >= told.version) return undefined
  shown[told.name] = told.version
  // What every window is sent is written once.
  return (told.text ??= JSON.stringify({ patch: { [told.name]: told.value } }))
}

// A slot that changed. A window shows the first slots by their labels: one that comes while it has room is added,
// and one that comes before the last it shows takes its place.
function tellSlot(held, told) {
  const { id, label, version } = told.slot
  const shown = held.get(id)
  if (shown && shown.version >= version) return undefined
  const row = { id, label, seats_left: told.slot.seats_left }
  let drop
  if (!shown && held.size >= SHOWN) {
    let last
    for (const one of held) if (!last || before(last[1].label, last[0], one[1].label, one[0])) last = one
    if (before(last[1].label, last[0], label, id)) return undefined
    held.delete(last[0])
    drop = [last[0]]
  }
  held.set(id, { label, version })
  if (drop) return JSON.stringify({ patch: { open_slots: { upsert: [row], drop } } })
  return (told.text ??= JSON.stringify({ patch: { open_slots: { upsert: [row] } } }))
}

function toAll(told) {
  for (const ws of wss.clients) if (ws.shown || ws.waiting) tell(ws, told)
}

// A slot that changed, told to every window when it is one of those they show.
function slotChanged(slot) {
  if (shown.some((one) => one.id === slot.id)) toAll({ slot })
}

// A booking that changed, told to its guest's windows.
function bookingChanged(row) {
  const told = { name: 'mine', version: row.version, value: [mine(row)] }
  for (const ws of windows.get(row.id) ?? []) tell(ws, told)
}

const mine = (row) => ({ id: row.id, party: row.party, state: row.state, name: row.name })

// The host opens a slot with a number of seats.
const opened = named(
  'open_slot',
  'insert into slots (label, seats_left) values ($1, $2) returning id, label, seats_left, version',
)
async function openSlot(ws, [label, seats]) {
  if (!ws.operator) throw new Forbidden()
  if (typeof label !== 'string' || !Number.isInteger(seats)) throw new Malformed()
  if (seats < 1) throw new Reject('a slot needs seats')
  const slot = (await pool.query(opened([label, seats]))).rows[0]
  // It is one of the slots every page shows when it comes before the last of them, or they are fewer.
  const at = shown.findIndex((one) => before(slot.label, slot.id, one.label, one.id))
  shown.splice(at < 0 ? shown.length : at, 0, { id: slot.id, label: slot.label })
  shown.length = Math.min(shown.length, SHOWN)
  slotChanged(slot)
  return slot.id
}

// The host changes the deposit. Guests keep seeing the quoted one until it is published.
const deposit = named('set_deposit', "update amounts set cents = $1 where name = 'deposit'")
async function setDeposit(ws, [cents]) {
  if (!ws.operator) throw new Forbidden()
  if (!Number.isSafeInteger(cents)) throw new Malformed()
  await pool.query(deposit([cents]))
}

const published = named(
  'publish_deposit',
  `update amounts set cents = (select cents from amounts where name = 'deposit'), version = version + 1
   where name = 'quoted' returning cents, version`,
)
async function publishDeposit(ws) {
  if (!ws.operator) throw new Forbidden()
  const { rows } = await pool.query(published([]))
  toAll({ name: 'quoted', version: rows[0].version, value: Number(rows[0].cents) })
}

// A guest asks for a slot. The booking is written first, which holds its row: a guest who has one is refused, and two
// requests of one guest come one after the other. The seats are taken when the slot has them, and the booking says so.
const asked = named(
  'request',
  `insert into bookings (id, slot, party, state, name, phone) values ($1, $2, $3, 'Pending', $4, $5)
   on conflict (id) do update set slot = excluded.slot, party = excluded.party, state = excluded.state,
     name = excluded.name, phone = excluded.phone
   where bookings.state not in ('Pending', 'Confirmed')
   returning id`,
)
const took = named(
  'take',
  `update slots set seats_left = seats_left - $2, version = version + 1 where id = $1 and seats_left >= $2
   returning id, label, seats_left, version`,
)
const answered = named(
  'answer',
  'update bookings set state = $2, version = version + 1 where id = $1 returning id, party, state, name, version',
)
async function request(ws, [slot, party, name, phone]) {
  if (typeof slot !== 'string' || !uuid.test(slot) || !Number.isInteger(party)) throw new Malformed()
  if (typeof name !== 'string' || typeof phone !== 'string') throw new Malformed()
  if (party < 1 || party > 8) throw new Reject('a table seats one to eight')
  const done = await transaction(async (client) => {
    const booked = await client.query(asked([ws.person, slot, party, name, phone]))
    if (!booked.rows[0]) throw new Reject('you already have a booking')
    const seats = await client.query(took([slot, party]))
    const booking = await client.query(answered([ws.person, seats.rows[0] ? 'Confirmed' : 'Declined']))
    return { slot: seats.rows[0], booking: booking.rows[0] }
  })
  if (done.slot) slotChanged(done.slot)
  bookingChanged(done.booking)
}

// The guest cancels. The seats go back to the slot.
const cancelled = named(
  'cancel',
  `update bookings set state = 'Cancelled', version = version + 1 where id = $1 and state = 'Confirmed'
   returning id, slot, party, state, name, version`,
)
const gave = named(
  'give',
  `update slots set seats_left = seats_left + $2, version = version + 1 where id = $1
   returning id, label, seats_left, version`,
)
async function cancel(ws) {
  const done = await transaction(async (client) => {
    const booking = await client.query(cancelled([ws.person]))
    if (!booking.rows[0]) throw new Reject('nothing to cancel')
    const slot = await client.query(gave([booking.rows[0].slot, booking.rows[0].party]))
    return { slot: slot.rows[0], booking: booking.rows[0] }
  })
  if (done.slot) slotChanged(done.slot)
  bookingChanged(done.booking)
}

// The guest asks to be forgotten. The name and the phone go. The seats stay taken.
const forgotten = named(
  'forget_me',
  `update bookings set name = null, phone = null, version = version + 1 where id = $1
   returning id, party, state, name, version`,
)
async function forgetMe(ws) {
  const { rows } = await pool.query(forgotten([ws.person]))
  if (rows[0]) bookingChanged(rows[0])
}

const calls = {
  open_slot: openSlot,
  set_deposit: setDeposit,
  publish_deposit: publishDeposit,
  request,
  cancel,
  forget_me: forgetMe,
}

async function answer(ws, text) {
  let message
  try {
    message = JSON.parse(text)
  } catch {
    return ws.close(1003)
  }
  const call = Object.hasOwn(calls, message.call) ? calls[message.call] : undefined
  if (!call || !Array.isArray(message.args)) return ws.close(1003)
  try {
    const ok = await call(ws, message.args)
    send(ws, { id: message.id, ok: ok ?? null })
  } catch (err) {
    if (err instanceof Reject) send(ws, { id: message.id, reject: err.message })
    else if (err instanceof Forbidden) send(ws, { id: message.id, failure: 'forbidden' })
    else if (err instanceof Malformed) ws.close(1003)
    else {
      console.error(err)
      send(ws, { id: message.id, failure: 'unavailable' })
    }
  }
}

// The page whole, as its window may see it, and what the window keeps of it: the version of each value that changes,
// and the slots it shows with the version of each.
const quoted = named('quoted', "select cents, version from amounts where name = 'quoted'")
const booked = named('mine', 'select id, party, state, name, version from bookings where id = $1')
async function screen(person) {
  const [amount, slots, booking] = await Promise.all([
    pool.query(quoted([])),
    pool.query(slotsShown([])),
    pool.query(booked([person])),
  ])
  const shown = {
    quoted: amount.rows[0].version,
    mine: booking.rows[0]?.version ?? -1,
    open_slots: new Map(slots.rows.map((slot) => [slot.id, { label: slot.label, version: slot.version }])),
  }
  const page = {
    quoted: Number(amount.rows[0].cents),
    open_slots: slots.rows.map(({ id, label, seats_left }) => ({ id, label, seats_left })),
    mine: booking.rows.map(mine),
  }
  return { page, shown }
}

// The person of a device, by the hash of its cookie: made the first time it comes.
const known = named('known', 'select id from people where device = $1')
const came = named('came', 'insert into people (device) values ($1) on conflict (device) do nothing returning id')
async function personOf(cookie) {
  const token = /(?:^|;\s*)device=([0-9a-f]{32})(?:;|$)/.exec(cookie ?? '')?.[1]
  if (!token) return undefined
  const device = crypto.createHash('sha256').update(token).digest()
  const { rows } = await pool.query(known([device]))
  if (rows[0]) return rows[0].id
  const made = await pool.query(came([device]))
  return made.rows[0]?.id ?? (await pool.query(known([device]))).rows[0].id
}

// What is not the socket is the page, when the port was given one to serve: the folder PAGES names.
const server = http.createServer(served(process.env.PAGES))

server.on('upgrade', async (request, socket, head) => {
  try {
    const person = request.url === '/live' ? await personOf(request.headers.cookie) : undefined
    if (!person) {
      socket.end('HTTP/1.1 400 Bad Request\r\n\r\n')
      return
    }
    const key = request.headers['x-operator-key']
    const operator =
      operatorKey !== '' &&
      typeof key === 'string' &&
      key.length === operatorKey.length &&
      crypto.timingSafeEqual(Buffer.from(key), Buffer.from(operatorKey))
    wss.handleUpgrade(request, socket, head, async (ws) => {
      ws.person = person
      ws.operator = operator
      windows.set(person, (windows.get(person) ?? new Set()).add(ws))
      ws.on('close', () => {
        const left = windows.get(person)
        left.delete(ws)
        if (left.size === 0) windows.delete(person)
      })
      ws.on('error', () => ws.terminate())
      // The window is among those a change is told to before its page is read, so it misses none after it: what it
      // is told meanwhile is kept, and sent after the page when the page did not have it.
      ws.waiting = []
      const calls = []
      ws.on('message', (data) => calls.push(data.toString()))
      // A page that cannot be read closes its window, and nothing else.
      const read = await screen(person).catch((err) => console.error(err))
      if (!read) return ws.terminate()
      const { page, shown } = read
      const waiting = ws.waiting
      ws.waiting = undefined
      ws.shown = shown
      send(ws, { screen: page })
      for (const told of waiting) tell(ws, told)
      ws.removeAllListeners('message')
      ws.on('message', (data) => answer(ws, data.toString()))
      for (const text of calls) answer(ws, text)
    })
  } catch (err) {
    console.error(err)
    socket.destroy()
  }
})

shown = (await pool.query(slotsShown([]))).rows.map(({ id, label }) => ({ id, label }))
server.listen(port, process.env.HOST ?? '127.0.0.1', () => console.log(`booking on Node.js, port ${port}`))
