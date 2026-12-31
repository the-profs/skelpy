// Projects of companies, each company's kept apart, as projects/teams/teams.sky says them, on Node.js with
// PostgreSQL. A window is a WebSocket at the first page, a person's companies, or at the page of one company, which
// only a member is let into: it is sent the page whole when it comes there, and then what changed of what it shows.
// A call is one statement, and is answered once PostgreSQL has it on disk. Every query of a company's rows names the
// company the window is in, which is how one company's rows are kept from another's.
import crypto from 'node:crypto'
import http from 'node:http'
import pg from 'pg'
import { WebSocketServer } from 'ws'
import { served } from '../../pages/serve.mjs'

const port = Number(process.env.PORT ?? 4000)
const pool = new pg.Pool({ connectionString: process.env.DATABASE_URL, max: Number(process.env.POOL ?? 16) })

// What the program says to the person when it refuses a call.
class Reject extends Error {}
// A call the caller may not make.
class Forbidden extends Error {}
// A call no window of the program sends.
class Malformed extends Error {}

const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/
// The number of a person, as their page shows it and a member types it.
const number = /^[0-9a-f]{32}$/
// How many rows a page shows of each of its lists: the companies of a person, and the first projects of a company
// by their titles.
const SHOWN = { mine: 50, all_projects: 100 }

// A statement PostgreSQL prepares once on a connection, by its name.
const named = (name, text) => (values) => ({ name, text, values })

const wss = new WebSocketServer({ noServer: true })
// The windows at each page: a person's first page, and the page of a company.
const pages = new Map()
const startOf = (person) => `start:${person}`
const pageOf = (company) => `in:${company}`

function enter(ws, page) {
  pages.set(page, (pages.get(page) ?? new Set()).add(ws))
}

function leave(ws, page) {
  const others = pages.get(page)
  others?.delete(ws)
  if (others?.size === 0) pages.delete(page)
}

function send(ws, message) {
  if (ws.readyState === ws.OPEN) ws.send(JSON.stringify(message))
}

// Whether a row comes before another in a list: by a number, or by a text in the order of its characters, as the
// database sorts it, and then by its id.
function before(order, id, than, thanId) {
  const by = typeof order === 'string' ? Buffer.compare(Buffer.from(order), Buffer.from(than)) : order - than
  return by < 0 || (by === 0 && id < thanId)
}

// What a page is told, told to a window at it. Two calls that change one thing are not always heard of in the order
// they were committed, and all that changes here only grows: a project is finished, a company gains a member. So a
// window is sent only what is further than what it shows. A window on its way to the page is told after it is sent
// the page.
function tell(ws, told) {
  if (ws.going?.page === told.page) return ws.going.waiting.push(told)
  if (ws.page !== told.page) return undefined
  const text = told.list ? tellRow(ws.shown[told.list], told) : tellValue(ws.shown, told)
  if (text && ws.readyState === ws.OPEN) ws.send(text)
}

function tellValue(shown, told) {
  if (shown[told.name] >= told.version) return undefined
  shown[told.name] = told.version
  // What every window of the page is sent is written once.
  return (told.text ??= JSON.stringify({ patch: { [told.name]: told.value } }))
}

// A row of a list. A window shows the first rows of the list: one that comes while it has room is added, and one that
// comes before the last it shows takes its place.
function tellRow(held, told) {
  const { list, id, order, version, row } = told
  const shown = held.get(id)
  if (shown && shown.version >= version) return undefined
  let drop
  if (!shown && held.size >= SHOWN[list]) {
    let last
    for (const one of held) if (!last || before(last[1].order, last[0], one[1].order, one[0])) last = one
    if (before(last[1].order, last[0], order, id)) return undefined
    held.delete(last[0])
    drop = [last[0]]
  }
  held.set(id, { order, version })
  if (drop) return JSON.stringify({ patch: { [list]: { upsert: [row], drop } } })
  return (told.text ??= JSON.stringify({ patch: { [list]: { upsert: [row] } } }))
}

function toPage(page, told) {
  told.page = page
  for (const ws of pages.get(page) ?? []) tell(ws, told)
}

// A company a person is now in, told to the person's first page.
function joined(person, member) {
  toPage(startOf(person), { list: 'mine', id: member.id, order: 0, version: 0, row: member })
}

// A project written, told to the page of its company: one finished is further than one that is not.
function written(company, project) {
  const told = { list: 'all_projects', id: project.id, order: project.title, version: Number(project.done), row: project }
  toPage(pageOf(company), told)
}

// A person makes a company, and is its first member.
const opened = named(
  'open_company',
  `with company as (
     insert into companies (name, members) values ($1, 1) returning id, name
   ), member as (
     insert into members (company, person) select id, $2 from company returning id, company
   )
   select member.id, member.company, company.name as company_name from member, company`,
)
async function openCompany(ws, [name]) {
  if (typeof name !== 'string') throw new Malformed()
  if (name === '') throw new Reject("write the company's name")
  const made = (await pool.query(opened([name, ws.person]))).rows[0]
  joined(ws.person, made)
  return made.company
}

// A member adds a person by their number. The pair of a company and a person is one row, so a person two members
// add at once is made a member once, and the company's count moves with it.
const added = named(
  'add_member',
  `with member as (
     insert into members (company, person) values ($1, $2) on conflict (company, person) do nothing
     returning id, company, person
   ), company as (
     update companies set members = members + 1 where id = $1 and exists (select 1 from member)
     returning name, members
   )
   select member.id, member.company, member.person, company.name as company_name, company.members
   from member, company`,
)
async function addMember(ws, [said]) {
  if (!ws.company) throw new Forbidden()
  if (typeof said !== 'string') throw new Malformed()
  if (!number.test(said)) throw new Reject('a number is 32 letters and digits')
  const { id, company, person, company_name, members } = (await pool.query(added([ws.company, said]))).rows[0] ?? {}
  if (!id) throw new Reject('already a member')
  toPage(pageOf(company), { name: 'members', version: members, value: members })
  joined(person, { id, company, company_name })
}

// A member adds a project to the company their window is in.
const project = named('add_project', 'insert into projects (company, title) values ($1, $2) returning id, title, done')
async function addProject(ws, [title]) {
  if (!ws.company) throw new Forbidden()
  if (typeof title !== 'string') throw new Malformed()
  if (title === '') throw new Reject("write the project's title")
  const made = (await pool.query(project([ws.company, title]))).rows[0]
  written(ws.company, made)
  return made.id
}

// A member finishes a project of the company their window is in: one of another company is none here.
const finished = named(
  'finish',
  'update projects set done = true where id = $1 and company = $2 returning id, title, done',
)
async function finish(ws, [id]) {
  if (!ws.company) throw new Forbidden()
  if (typeof id !== 'string' || !uuid.test(id)) throw new Malformed()
  const { rows } = await pool.query(finished([id, ws.company]))
  if (!rows[0]) throw new Reject('no such project')
  written(ws.company, rows[0])
}

const calls = { open_company: openCompany, add_member: addMember, add_project: addProject, finish }

// The first page of a person: their number, and the companies they are in. And what the window keeps of it.
const mine = named(
  'mine',
  `select m.id, m.company, c.name as company_name from members m join companies c on c.id = m.company
   where m.person = $1 order by m.id limit ${SHOWN.mine}`,
)
async function start(person) {
  const { rows } = await pool.query(mine([person]))
  const shown = { mine: new Map(rows.map((row) => [row.id, { order: 0, version: 0 }])) }
  return { page: { caller: person.replaceAll('-', ''), mine: rows }, shown }
}

// The page of a company, for a member: its name, its first projects by their titles, and how many members it has.
// A person who is no member is sent nothing of it.
const theirs = named(
  'theirs',
  `select c.id, c.name, c.members from members m join companies c on c.id = m.company
   where m.company = $1 and m.person = $2`,
)
const projects = named(
  'all_projects',
  `select id, title, done from projects where company = $1 order by title, id limit ${SHOWN.all_projects}`,
)
async function page(person, company) {
  const [held, shows] = await Promise.all([pool.query(theirs([company, person])), pool.query(projects([company]))])
  if (!held.rows[0]) return undefined
  const { id, name, members } = held.rows[0]
  const shown = {
    members,
    all_projects: new Map(shows.rows.map((row) => [row.id, { order: row.title, version: Number(row.done) }])),
  }
  return { page: { here: [{ id, name }], all_projects: shows.rows, members }, shown }
}

// A window taken to the page of a company, or to the first page: it is among the windows of the page before the page
// is read, so it misses nothing the page is told after, and it stays at the page it was at until it is let in.
// Whether its person was let in.
async function go(ws, company) {
  const to = company ? pageOf(company) : startOf(ws.person)
  const going = (ws.going = { page: to, waiting: [] })
  enter(ws, to)
  const read = company ? await page(ws.person, company) : await start(ws.person)
  ws.going = undefined
  if (!read) {
    if (ws.page !== to) leave(ws, to)
    return false
  }
  if (ws.page && ws.page !== to) leave(ws, ws.page)
  Object.assign(ws, { page: to, company, shown: read.shown })
  send(ws, company ? { screen: read.page, in: company } : { screen: read.page })
  for (const told of going.waiting) tell(ws, told)
  return true
}

async function answer(ws, text) {
  let message
  try {
    message = JSON.parse(text)
  } catch {
    return ws.close(1003)
  }
  try {
    if (message.go !== undefined) {
      if (message.go !== null && !(typeof message.go === 'string' && uuid.test(message.go))) return ws.close(1003)
      if (!(await go(ws, message.go))) send(ws, { id: message.id, failure: 'forbidden' })
      return
    }
    const call = Object.hasOwn(calls, message.call) ? calls[message.call] : undefined
    if (!call || !Array.isArray(message.args)) return ws.close(1003)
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
    const url = new URL(request.url, 'http://localhost')
    const person = url.pathname === '/live' ? await personOf(request.headers.cookie) : undefined
    const asks = url.searchParams.get('in')
    if (!person || (asks !== null && !uuid.test(asks))) {
      socket.end('HTTP/1.1 400 Bad Request\r\n\r\n')
      return
    }
    wss.handleUpgrade(request, socket, head, async (ws) => {
      ws.person = person
      ws.on('close', () => {
        if (ws.page) leave(ws, ws.page)
        if (ws.going) leave(ws, ws.going.page)
      })
      ws.on('error', () => ws.terminate())
      // What the window says while its first page is read is answered after the page.
      const asked = []
      ws.on('message', (data) => asked.push(data.toString()))
      // A person at the address of a company they are no member of is at their own companies. A page that cannot be
      // read closes its window, and nothing else.
      try {
        if (!asks || !(await go(ws, asks))) await go(ws, null)
      } catch (err) {
        console.error(err)
        return ws.terminate()
      }
      ws.removeAllListeners('message')
      // A window's calls are answered one after the other, as it sent them.
      let last = Promise.resolve()
      const next = (text) => (last = last.then(() => answer(ws, text)))
      ws.on('message', (data) => next(data.toString()))
      for (const text of asked) next(text)
    })
  } catch (err) {
    console.error(err)
    socket.destroy()
  }
})

server.listen(port, process.env.HOST ?? '127.0.0.1', () => console.log(`teams on Node.js, port ${port}`))
