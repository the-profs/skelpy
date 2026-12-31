// Evening courses of a language school, as projects/courses says them, on Node.js with PostgreSQL.
// A window is a WebSocket: it is sent the page whole when it opens, and then what changed of what it shows.
// A call is a transaction, and is answered once PostgreSQL has it on disk. What changes the places of a course
// holds the course's row meanwhile, so the seats and the line of a course are changed by one call at a time.
// Two calls that change one row are not always heard of in the order they were committed: so a row that changes has
// a version, and a window is sent only what is newer than what it shows.
// The registry is a database of its own: a transaction says what it is to be told, and a task tells it after.
import crypto from 'node:crypto'
import http from 'node:http'
import pg from 'pg'
import { WebSocketServer } from 'ws'
import { served } from '../../pages/serve.mjs'

const port = Number(process.env.PORT ?? 4000)
const operatorKey = process.env.OPERATOR_KEY ?? ''
const pool = new pg.Pool({ connectionString: process.env.DATABASE_URL, max: Number(process.env.POOL ?? 16) })
const registry = new pg.Pool({ connectionString: process.env.REGISTRY_URL, max: 2 })

// What the program says to the person when it refuses a call.
class Reject extends Error {}
// A call the caller may not make.
class Forbidden extends Error {}
// A call no window of the program sends.
class Malformed extends Error {}

// An id, as a page shows it or without its hyphens.
const uuid = /^[0-9a-f]{8}-?[0-9a-f]{4}-?[0-9a-f]{4}-?[0-9a-f]{4}-?[0-9a-f]{12}$/
const isId = (value) => typeof value === 'string' && uuid.test(value)
// How many rows a page shows of each of its lists.
const SHOWN = { all_courses: 50, seats_left: 50, mine: 20, my_class: 100 }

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

const place = 'id, turn, course, teacher, student, state, name, mark, version'
const coursesShown = `select id, title from courses order by title, id limit ${SHOWN.all_courses}`
const seatsShown = `select s.course as id, s."left", c.title, s.version from seats s left join courses c on c.id = s.course
  order by s.since limit ${SHOWN.seats_left}`
// The courses whose seats every page shows: the first that were given seats.
let seated = new Set()

const wss = new WebSocketServer({ noServer: true })
// The windows of each person, which are sent what changes of their places and of their class.
const windows = new Map()

function send(ws, message) {
  if (ws.readyState === ws.OPEN) ws.send(JSON.stringify(message))
}

// What a student's page says of a place, and what the teacher's says of it.
const views = {
  mine: (row) => ({ id: row.id, course: row.course, state: row.state, name: row.name, mark: row.mark }),
  my_class: (row) => ({ id: row.id, course: row.course, turn: row.turn, state: row.state, name: row.name, mark: row.mark }),
}

// Whether a row comes before another in a list: by a number, or by a text in the order of its characters, as the
// database sorts it, and then by its id.
function before(order, id, than, thanId) {
  const by = typeof order === 'string' ? Buffer.compare(Buffer.from(order), Buffer.from(than)) : order - than
  return by < 0 || (by === 0 && id < thanId)
}

// A row told to a window. A window keeps the rows it shows of each list, with the version of each, and is sent a row
// only when it is newer than the one it shows. It shows the first rows of a list, the courses by their titles and
// the places by their turn: a row that comes while it has room is added, and one that comes before the last it shows
// takes its place. A window whose page is still being read is told after the page.
function tell(ws, told) {
  if (ws.waiting) return ws.waiting.push(told)
  const { list, id, order, version, row } = told
  const held = ws.shown[list]
  const shown = held.get(id)
  if (shown && shown.version >= version) return
  let text = told.text
  if (!shown && held.size >= SHOWN[list]) {
    let last
    for (const one of held) if (!last || before(last[1].order, last[0], one[1].order, one[0])) last = one
    if (before(last[1].order, last[0], order, id)) return
    held.delete(last[0])
    text = JSON.stringify({ patch: { [list]: { upsert: [row], drop: [last[0]] } } })
  }
  held.set(id, { order, version })
  // What most windows are sent is written once.
  text ??= told.text = JSON.stringify({ patch: { [list]: { upsert: [row] } } })
  if (ws.readyState === ws.OPEN) ws.send(text)
}

// A place that changed, told to its student's windows and to its teacher's.
function changed(row) {
  for (const [list, person] of [['mine', row.student], ['my_class', row.teacher]]) {
    const told = { list, id: row.id, order: row.turn, version: row.version, row: views[list](row) }
    for (const ws of windows.get(person) ?? []) tell(ws, told)
  }
}

function toAll(told) {
  for (const ws of wss.clients) if (ws.shown || ws.waiting) tell(ws, told)
}

// The seats of a course that changed, told to every window when the course is one of those whose seats they show.
function seatsChanged(course, left, title, version) {
  if (seated.has(course)) toAll({ list: 'seats_left', id: course, order: 0, version, row: { id: course, left, title } })
}

// The office opens a course with its teacher.
const opened = named('open_course', 'insert into courses (title, teacher) values ($1, $2) returning id, title')
async function openCourse(ws, [title, teacher]) {
  if (!ws.operator) throw new Forbidden()
  if (typeof title !== 'string' || !isId(teacher)) throw new Malformed()
  if (title === '') throw new Reject('a course needs a title')
  const { rows } = await pool.query(opened([title, teacher]))
  toAll({ list: 'all_courses', id: rows[0].id, order: rows[0].title, version: 0, row: rows[0] })
  return rows[0].id
}

// The office adds seats to a course.
const added = named(
  'add_seats',
  `with added as (
     insert into seats (course, "left") values ($1, $2)
     on conflict (course) do update set "left" = seats."left" + excluded."left", version = seats.version + 1
     returning course, "left", version, (xmax = 0) as made
   )
   select added.*, (select title from courses where id = added.course) as title from added`,
)
// The office's seats are added one call at a time, so the courses every window shows the seats of are the first that
// were given seats in the database, whichever call is answered first.
let adding = Promise.resolve()
async function addSeats(ws, [course, n]) {
  if (!ws.operator) throw new Forbidden()
  if (!isId(course) || !Number.isSafeInteger(n)) throw new Malformed()
  if (n < 1) throw new Reject('add at least one seat')
  const made = adding.then(async () => {
    const { rows } = await pool.query(added([course, n]))
    if (rows[0].made && seated.size < SHOWN.seats_left) seated.add(rows[0].course)
    return rows[0]
  })
  adding = made.catch(() => {})
  const seats = await made
  seatsChanged(seats.course, Number(seats.left), seats.title, seats.version)
}

// A student asks for a place in a course: a seat is taken, or the student waits. One who holds a place in the course
// already is given no other, and is not told so. The course's row is held first: what asks for a place in the
// course, or gives one back, comes one at a time.
const course = named('course', 'select id, teacher, title from courses where id = $1 for update')
const asked = named(
  'enrol',
  `with held as (
     select 1 from enrolments where course = $1 and student = $2 and state <> 'Withdrawn'
   ), took as (
     update seats set "left" = "left" - 1, version = version + 1
     where course = $1 and "left" > 0 and not exists (select 1 from held)
     returning "left", version
   ), asked as (
     insert into enrolments (course, teacher, student, state, name)
     select $1, $3, $2, (case when exists (select 1 from took) then 'Admitted' else 'Waiting' end)::place_state, $4
     where not exists (select 1 from held)
     returning ${place}
   ), told as (
     insert into outbox (enrolment, course, student, adds)
     select id, course, student, true from asked where state = 'Admitted'
   )
   select asked.*, (select "left" from took) as "left", (select version from took) as seats from asked`,
)
async function enrol(ws, [id, name]) {
  if (!isId(id) || typeof name !== 'string') throw new Malformed()
  if (name === '') throw new Reject('write your name')
  const done = await transaction(async (client) => {
    const found = await client.query(course([id]))
    if (!found.rows[0]) throw new Reject('no such course')
    const { rows } = await client.query(asked([found.rows[0].id, ws.person, found.rows[0].teacher, name]))
    return { row: rows[0], title: found.rows[0].title }
  })
  if (!done.row) return
  changed(done.row)
  if (done.row.state === 'Admitted') {
    seatsChanged(done.row.course, Number(done.row.left), done.title, done.row.seats)
    register()
  }
}

// A student withdraws. A seat held passes to the first who waits for the course, or back to the course.
const held = named('held', 'select course, student from enrolments where id = $1')
const gone = named(
  'withdraw',
  `with held as (
     select state from enrolments where id = $1
   ), gone as (
     update enrolments e set state = 'Withdrawn', version = e.version + 1 from held
     where e.id = $1 and held.state <> 'Withdrawn'
     returning e.id, e.turn, e.course, e.teacher, e.student, e.state, e.name, e.mark, e.version
   ), promoted as (
     update enrolments set state = 'Admitted', version = version + 1
     where id = (
       select w.id from enrolments w, held
       where held.state = 'Admitted' and w.course = $2 and w.state = 'Waiting' order by w.turn limit 1
     )
     returning ${place}
   ), back as (
     update seats s set "left" = s."left" + 1, version = s.version + 1 from held
     where held.state = 'Admitted' and s.course = $2 and not exists (select 1 from promoted)
     returning s."left", s.version
   ), told as (
     insert into outbox (enrolment, course, student, adds)
     select $1, null, null, false from held where held.state = 'Admitted'
     union all
     select id, course, student, true from promoted
   )
   select changed.*, (select state from held) as was, (select "left" from back) as "left",
     (select version from back) as seats
   from (select * from gone union all select * from promoted) changed`,
)
async function withdraw(ws, [id]) {
  if (!isId(id)) throw new Malformed()
  const own = (await pool.query(held([id]))).rows[0]
  if (own?.student !== ws.person) throw new Forbidden()
  const done = await transaction(async (client) => {
    const found = await client.query(course([own.course]))
    const { rows } = await client.query(gone([id, own.course]))
    if (rows.length === 0) throw new Reject('already withdrawn')
    return { rows, title: found.rows[0].title }
  })
  for (const row of done.rows) changed(row)
  const [first] = done.rows
  if (first.left !== null) seatsChanged(own.course, Number(first.left), done.title, first.seats)
  if (first.was === 'Admitted') register()
}

// The teacher of the course marks a student admitted to it, from 1 to 10.
const teacher = named('teacher', 'select teacher from enrolments where id = $1')
const marked = named(
  'mark',
  `with marked as (
     update enrolments set mark = $2, version = version + 1
     where id = $1 and teacher = $3 and state = 'Admitted'
     returning ${place}
   )
   select e.teacher as taught_by, marked.* from enrolments e left join marked on true where e.id = $1`,
)
async function mark(ws, [id, grade]) {
  if (!isId(id) || !Number.isInteger(grade)) throw new Malformed()
  const within = grade >= 1 && grade <= 10
  const { rows } = await pool.query(within ? marked([id, grade, ws.person]) : teacher([id]))
  if ((rows[0]?.taught_by ?? rows[0]?.teacher) !== ws.person) throw new Forbidden()
  if (!within) throw new Reject('a mark is from 1 to 10')
  if (rows[0].id === null) throw new Reject('only a student admitted is marked')
  changed(rows[0])
}

// A student asks to be forgotten: the name and the marks go, and the place in the course stays.
const forgotten = named(
  'forget_me',
  `update enrolments set name = null, mark = null, version = version + 1
   where student = $1 and (name is not null or mark is not null)
   returning ${place}`,
)
async function forgetMe(ws) {
  const { rows } = await pool.query(forgotten([ws.person]))
  for (const row of rows) changed(row)
}

// What the registry holds for a course, for the office.
const registered = named(
  'registrations',
  'select enrolment, course, student from registrations where course = $1 order by enrolment',
)
async function registrations(ws, [id]) {
  if (!ws.operator) throw new Forbidden()
  if (!isId(id)) throw new Malformed()
  return (await registry.query(registered([id]))).rows
}

// The registry told what the outbox holds, in the order it was written, as long as it holds any: the registry is
// written first, and then the outbox says it was. What stops between the two is done again, and says the same.
const outbox = named('outbox', 'select id, enrolment, course, student, adds from outbox order by id limit 500')
const add = named(
  'add',
  `insert into registrations (enrolment, course, student)
   select * from unnest($1::uuid[], $2::uuid[], $3::uuid[]) on conflict (enrolment) do nothing`,
)
const take = named('take', 'delete from registrations where enrolment = any($1::uuid[])')
const settled = named(
  'settled',
  `with done as (delete from outbox where id = any($1::bigint[]))
   update enrolments set registered = true where id = any($2::uuid[])`,
)
let registering = false
let more = false
async function register() {
  more = true
  if (registering) return
  registering = true
  try {
    while (more) {
      more = false
      for (;;) {
        const { rows } = await pool.query(outbox([]))
        if (rows.length === 0) break
        const adds = rows.filter((row) => row.adds)
        const left = rows.filter((row) => !row.adds).map((row) => row.enrolment)
        const client = await registry.connect()
        try {
          await client.query('begin')
          if (adds.length > 0) {
            const column = (name) => adds.map((row) => row[name])
            await client.query(add([column('enrolment'), column('course'), column('student')]))
          }
          if (left.length > 0) await client.query(take([left]))
          await client.query('commit')
        } catch (err) {
          await client.query('rollback')
          throw err
        } finally {
          client.release()
        }
        await pool.query(settled([rows.map((row) => row.id), adds.map((row) => row.enrolment)]))
      }
    }
  } catch (err) {
    console.error(err)
    setTimeout(register, 1000)
  } finally {
    registering = false
  }
}

const calls = {
  open_course: openCourse,
  add_seats: addSeats,
  enrol,
  withdraw,
  mark,
  forget_me: forgetMe,
  registrations,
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

// The page whole, as its window may see it, and what the window keeps of it: the rows it shows of each list, with
// the version of each.
const minePlaces = named('mine', `select ${place} from enrolments where student = $1 order by turn limit ${SHOWN.mine}`)
const classPlaces = named(
  'my_class',
  `select ${place} from enrolments where teacher = $1 order by turn limit ${SHOWN.my_class}`,
)
const allCourses = named('all_courses', coursesShown)
const allSeats = named('seats_left', seatsShown)
async function screen(ws) {
  const [courses, seats, mine, myClass] = await Promise.all([
    pool.query(allCourses([])),
    pool.query(allSeats([])),
    pool.query(minePlaces([ws.person])),
    pool.query(classPlaces([ws.person])),
  ])
  const places = (rows) => new Map(rows.map((row) => [row.id, { order: row.turn, version: row.version }]))
  const shown = {
    all_courses: new Map(courses.rows.map((row) => [row.id, { order: row.title, version: 0 }])),
    seats_left: new Map(seats.rows.map((row) => [row.id, { order: 0, version: row.version }])),
    mine: places(mine.rows),
    my_class: places(myClass.rows),
  }
  const page = {
    caller: ws.person,
    all_courses: courses.rows,
    seats_left: seats.rows.map((row) => ({ id: row.id, left: Number(row.left), title: row.title })),
    mine: mine.rows.map(views.mine),
    my_class: myClass.rows.map(views.my_class),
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
      // The window is among those a row is told to before its page is read, so it misses none after it: what it is
      // told meanwhile is kept, and sent after the page when the page did not have it.
      ws.waiting = []
      const asked = []
      ws.on('message', (data) => asked.push(data.toString()))
      // A page that cannot be read closes its window, and nothing else.
      const read = await screen(ws).catch((err) => console.error(err))
      if (!read) return ws.terminate()
      const { page, shown } = read
      const waiting = ws.waiting
      ws.waiting = undefined
      ws.shown = shown
      send(ws, { screen: page })
      for (const told of waiting) tell(ws, told)
      ws.removeAllListeners('message')
      ws.on('message', (data) => answer(ws, data.toString()))
      for (const text of asked) answer(ws, text)
    })
  } catch (err) {
    console.error(err)
    socket.destroy()
  }
})

seated = new Set((await pool.query(seatsShown)).rows.map((seats) => seats.id))
// What a server that stopped left for the registry is told it now.
register()
server.listen(port, process.env.HOST ?? '127.0.0.1', () => console.log(`courses on Node.js, port ${port}`))
