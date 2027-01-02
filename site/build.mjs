#!/usr/bin/env node
// Builds the site of Skelpy, which GitHub Pages serves: `node site/build.mjs [folder]`. It needs nothing installed
// but Node. A page is a file of `pages/`, whose first line says its address, its title, and its description; the
// frame around it, the colours of its code, the sitemap, and what a search engine reads are made here, once.
// Every page is drawn on one blue line, which `assets/site.js` runs through the anchors a page places (`data-wire`).
import { createHash } from 'node:crypto'
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const out = process.argv[2] ?? join(here, '..', '_site')

// Where the site is served. A domain of its own changes these two, and nothing else.
const ORIGIN = process.env.SITE_ORIGIN ?? 'https://the-profs.github.io'
const BASE = process.env.SITE_BASE ?? '/skelpy/'
const REPO = 'https://github.com/the-profs/skelpy'
const DOCS = `${REPO}/blob/main/docs`

// The roadmap is read from the documents that hold it, so the site says what they say and is never edited for it.
const read = (name) => readFileSync(join(here, '..', 'docs', name), 'utf8')
const foundation = read('foundation-roadmap.md')
const steps = new Map()
for (const [, id, name, status] of foundation.matchAll(/^\| ([A-J]\d+) \| ([^|]+?) \| (.*)$/gm)) {
  steps.set(id, { id, name, done: status.startsWith('Done'), day: /^Done, (\d+ \w+ \d{4})/.exec(status)?.[1] })
}

// The pieces of Skelpy that a page may name before they are built, by the steps that make them. A page writes
// `{{coming:piece}}` beside one, which is a small tag until each of its steps is done in the roadmap, and nothing after.
// `{{state:piece}}` is the same tag where a page lists what is planned, and says Built once the piece is.
const pieces = {
  protocol: ['G1'], // the protocol of data
  clients: ['G2', 'G3'], // the client library, and the clients made from a program
  offline: ['G4'],
  native: ['J1', 'J2'], // native functions and native systems
  library: ['H2'], // the runtime as a library
  devices: ['G2', 'G3', 'G4', 'H2', 'J2'], // every device that is not a browser: Skelpy Native
  tools: ['I1', 'I2'], // the language server, the formatter, and the debugger that replays
  e1: ['E1'], // the steps of the fast runtime
  e2: ['E2'],
  e3: ['E3'],
  e4: ['E4'],
  e5: ['E5'], // each piece beside its own kind
  e6: ['E6'], // screens compiled to JavaScript
  machine: ['J3'],
}

// The version of the last release is written once, in Cargo.toml.
const version = /^\[workspace\.package\][^[]*?^version = "([^"]+)"/ms.exec(readFileSync(join(here, '..', 'Cargo.toml'), 'utf8'))[1]

// Skelpy One is four modules. Each takes the place of one layer of a stack that exists, and can be taken alone. They
// are named here once: the menu, the foot of every page, and the line of four stops on a module's own page
// (`{{modules:front}}`) are drawn from this list. `piece` names the steps a module still waits for, if any.
const modules = [
  { id: 'front', path: 'frontend/', name: 'Front', holds: 'screens' },
  { id: 'back', path: 'backend/', name: 'Back', holds: 'server' },
  { id: 'store', path: 'database/', name: 'Store', holds: 'data' },
  { id: 'native', path: 'native/', name: 'Native', holds: 'devices', piece: 'devices' },
]
// What every module is made of, and what is said about all of them.
const base = [
  ['language/', 'Language'],
  ['privacy/', 'Privacy'],
  ['ai/', 'AI'],
  ['performance/', 'Speed'],
]
const after = [
  ['adopt/', 'Adopt'],
  ['roadmap/', 'Roadmap'],
]

const escape = (text) => text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')

// The words of Skelpy that a page colours. The grammar is docs/spec/grammar.md; this list is only for the eye.
const words =
  'export|shared|local|effect|pure|allow|anyone|test|expect|record|view|flow|personal|of|to|let|match|if|else|reject|forget|caller|session|as|import|limit|sort|tenant|members|relation|secret|replica|reads|for|in|key|and|or|not|true|false|gate|after|then|use|enum|return|bench|measure|widget|from|on|style|declassify|some|none|is'
const colours = {
  sky: new RegExp(`(\\/\\/[^\\n]*)|("(?:[^"\\\\\\n]|\\\\.)*")|\\b(\\d[\\d_]*(?:\\.\\d+)?)\\b|\\b(${words})\\b|\\b([A-Z][A-Za-z0-9]*)\\b|(<-|->)`, 'g'),
  skyview: /(<!--[\s\S]*?-->)|("[^"\n]*")|()(<\/?[A-Za-z][\w-]*|\/?>)|(\{[^}\n]*\})|((?<=\s)[@:]?[\w-]+(?==))/g,
  sh: /(#[^\n]*)|("[^"\n]*")|()((?<=^|\n|\| )(?:skelpy|curl|sh|irm|iex|git|cd|cargo)\b)/g,
  text: /()()()(^error[^\n]*)|((?:-->|= see:)[^\n]*)|(\^+)/gm,
}
const classes = ['c', 's', 'n', 'k', 't', 'o']

function colour(code, lang) {
  const pattern = colours[lang]
  if (!pattern) return escape(code)
  let html = ''
  let last = 0
  for (const match of code.matchAll(pattern)) {
    const group = match.slice(1).findIndex((part) => part)
    if (group < 0) continue
    html += escape(code.slice(last, match.index)) + `<span class="${classes[group]}">${escape(match[0])}</span>`
    last = match.index + match[0].length
  }
  return html + escape(code.slice(last))
}

// `<code-block lang="sky" title="life.sky" note="one file" bad="5">` holds a program as it is written, with no
// character escaped. Each line is an element of its own, so a page can light one, and `bad` names the lines the
// compiler refuses. What a terminal prints, `sh` and `text`, is drawn as a terminal.
function blocks(html) {
  return html.replace(/<code-block lang="(\w+)"((?: [\w-]+="[^"]*")*)>\n?([\s\S]*?)\s*<\/code-block>/g, (_, lang, rest, code) => {
    const said = Object.fromEntries([...rest.matchAll(/ ([\w-]+)="([^"]*)"/g)].map(([, key, value]) => [key, value]))
    const bad = new Set((said.bad ?? '').split(',').filter(Boolean).map(Number))
    const terminal = lang === 'sh' || lang === 'text'
    const lines = colour(code, lang)
      .split('\n')
      .map((line, at) => `<span class="ln${bad.has(at + 1) ? ' ln--bad' : ''}"${terminal ? ` style="--i:${at}"` : ''}>${line || ' '}</span>`)
      .join('\n')
    const bar = said.title ? `<figcaption><b>${escape(said.title)}</b>${said.note ? `<span>${escape(said.note)}</span>` : ''}</figcaption>` : ''
    return `<figure class="code${terminal ? ' code--out' : ''}${said.class ? ' ' + said.class : ''}">${bar}<pre><code class="lang-${lang}">${lines}</code></pre></figure>`
  })
}

// The comparisons of each piece and the measures the changelog gives are written once, in compare.json.
const compare = JSON.parse(readFileSync(join(here, 'compare.json'), 'utf8'))
const cell = { yes: ['yes', 'Built in'], add: ['add', 'Add-on'], no: ['no', 'No'] }

// How many rows of a piece's table each tool has in the box, drawn as beads on a line: a full bead is built in, a
// ring is something you add, and a gap is something it does not do.
function tally(piece) {
  const { with: others, rows } = compare.pieces[piece]
  const one = (name, at) => {
    const cells = rows.map(([, ...values]) => values[at])
    const has = cells.filter((value) => value === 'yes').length
    const beads = cells.map((value, row) => `<i class="${cell[value]?.[0] ?? 'add'}" style="--j:${row}"></i>`).join('')
    return `<li${at ? '' : ' class="me"'}><b>${escape(name)}</b><span class="tally__w">${beads}</span><strong>${has}<small>of ${rows.length} built in</small></strong></li>`
  }
  return `<ol class="tally" data-lit="30" aria-label="How many of these ${rows.length} come built in">${['Skelpy', ...others].map(one).join('')}</ol>`
}

// A piece beside three others, row by row.
function matrix(piece) {
  const { with: others, rows } = compare.pieces[piece]
  const head = ['Skelpy', ...others].map((name, at) => `<th scope="col"${at ? '' : ' class="me"'}>${escape(name)}</th>`).join('')
  const body = rows
    .map(([what, ...cells]) => `<tr><th scope="row">${escape(what)}</th>${cells.map((value, at) => `<td class="${cell[value]?.[0] ?? 'add'}${at ? '' : ' me'}">${escape(cell[value]?.[1] ?? value)}</td>`).join('')}</tr>`)
    .join('')
  return `${tally(piece)}<div class="scroll"><table class="matrix"><thead><tr><td></td>${head}</tr></thead><tbody>${body}</tbody></table></div><p class="fine">${escape(compare.legend)}</p>`
}

// The comparison of step E4 (docs/compare.md), as its tables say it: what each stack answered in a second, the
// processor a visit cost it, and the memory it held, for each program and each number of visitors at once. A page draws
// the time a thousand visits took, so the short line is the fast one, as everywhere on the site; the stacks are in the
// order they finished, and Skelpy's line is the blue one wherever it came.
const raced = compare.raced
const METHOD = `${DOCS}/compare.md`
// One measure, drawn as the time each took: the lines in the order they finished, each filled in its true share of
// the slowest, and Skelpy's the blue one wherever it came. One that never finished is a dashed line that says why.
function drawn(what, runs, foot, say = time) {
  const most = Math.max(...runs.map((run) => run.amount ?? 0))
  const lines = [...runs]
    .sort((a, b) => (a.amount ?? Infinity) - (b.amount ?? Infinity))
    .map(({ name, amount, me, never }) => {
      const share = amount == null ? 1 : amount / most
      const kind = `${me ? ' bars__lane--me' : ''}${amount == null ? ' bars__lane--never' : ''}`
      return `<div class="bars__lane${kind}" style="--w:${+(share * 100).toPrecision(3)}%;--k:${+share.toPrecision(2)}"><span>${escape(name)}</span><i></i><b>${amount == null ? escape(never) : say(amount)}</b></div>`
    })
    .join('')
  return `<li data-lit><i class="node"></i><p class="bars__what">${escape(what)}</p>${lines}<p class="bars__x">${foot}</p></li>`
}
const counted = (n) => `<b data-count="${n}">${n.toLocaleString('en')}</b>`
function lanes(programs) {
  return `<ol class="bars bars--race" aria-label="The time a thousand visits took on each stack, with ${raced.shown} visitors at once">${programs
    .map(({ what, at }) => {
      const runs = at[raced.shown].map(([visits], place) => ({ name: raced.stacks[place], amount: 1e9 / visits, me: place === 0 }))
      return drawn(what, runs, `${counted(at[raced.shown][0][0])} visits a second`)
    })
    .join('')}</ol>`
}
// Every run of the comparison: the visits a stack answered in a second, and under them what one cost and what was held.
function racedTable() {
  const head = raced.stacks.map((name, place) => `<th scope="col"${place ? '' : ' class="me"'}>${escape(name)}</th>`).join('')
  const rows = raced.programs
    .flatMap(({ program, at }) =>
      Object.entries(at).map(([visitors, runs]) => `<tr><th scope="row"><code>${program}</code>, ${visitors} at once</th>${runs.map(([visits, cpu, memory], place) => `<td${place ? '' : ' class="me"'}><b>${visits.toLocaleString('en')}</b><span>${cpu.toFixed(2)} ms · ${memory} MB</span></td>`).join('')}</tr>`),
    )
    .join('')
  return `<div class="scroll"><table class="table table--raced"><thead><tr><th scope="col">Visits a second</th>${head}</tr></thead><tbody>${rows}</tbody></table></div>`
}

// The stores side by side, the first part of step E5 (docs/compare.md): the log of Skelpy beside three stores, each
// asked for the same commits, the same read, and the same person erased. A page draws three of its measures as the time
// each took; a store that still holds an erased person after what it has to clean itself never finished that one.
const stores = compare.stores
const STORES = `${DOCS}/compare.md#the-stores-side-by-side`
const ofStores = (values, one) => values.map((value, place) => ({ name: stores.names[place], me: place === 0, ...one(value) }))
function storeLanes() {
  const written = ofStores(stores.commits[1], (commits) => ({ amount: 1e6 / commits }))
  const read = ofStores(stores.read.half, (micros) => ({ amount: micros }))
  const gone = ofStores(stores.erased[stores.shown], ([erase, clean, left]) => (left ? { never: 'not yet' } : { amount: (erase + (clean ?? 0)) * 1000 }))
  return `<ol class="bars bars--race" aria-label="The time each store took: to make a commit durable, to read an event by its number, and to have nothing of an erased person in its files">${[
    drawn('One commit, made durable on the disk', written, `${counted(stores.commits[1][0])} commits a second`),
    drawn('One event read by its number, in a log of a million', read, `${counted(stores.read.second[0])} reads a second`),
    drawn(`A person who wrote ${stores.shown} notes, gone from every file`, gone, `<b>0</b> files left to clean`),
  ].join('')}</ol>`
}
// Every measure of the stores: under a person erased, what the store then needs to take the bytes away, and whether
// that did it.
function storesTable() {
  const head = stores.names.map((name, place) => `<th scope="col"${place ? '' : ' class="me"'}>${escape(name)}</th>`).join('')
  const row = (what, cells) => `<tr><th scope="row">${what}</th>${cells.map(([value, under], place) => `<td${place ? '' : ' class="me"'}><b>${value}</b>${under ? `<span>${under}</span>` : ''}</td>`).join('')}</tr>`
  const plain = (values, unit) => values.map((value) => [`${value.toLocaleString('en')}${unit}`])
  const erased = Object.entries(stores.erased).map(([notes, runs]) =>
    row(
      `A person of ${notes} notes erased`,
      runs.map(([erase, clean, left]) => [time(erase * 1000), clean == null ? 'nothing to clean' : `+ ${time(clean * 1000)}, ${left ? `still in ${left} files` : 'then gone'}`]),
    ),
  )
  const rows = [
    row('Commits a second, one writer', plain(stores.commits[1], '')),
    row('Commits a second, sixteen at once', plain(stores.commits[16], '')),
    row('An event read by its number, half of the reads', plain(stores.read.half, ' µs')),
    row('The same, 99 reads in 100', plain(stores.read.most, ' µs')),
    row('A million events on the disk', plain(stores.megabytes, ' MB')),
    ...erased,
  ].join('')
  return `<div class="scroll"><table class="table table--raced"><thead><tr><th scope="col">Middle of three runs</th>${head}</tr></thead><tbody>${rows}</tbody></table></div>`
}
const storesFine = `Each line fills in its true share of the slowest, the middle of three runs on ${stores.when}. Skelpy and SQLite run inside the process that asks them, PostgreSQL and KurrentDB behind a socket, as each is used. PostgreSQL deleted the rows; after its vacuum and its checkpoint its files still held the notes.`
function storesRaced() {
  return `${storeLanes()}<p class="fine">${storesFine} <a href="${STORES}">The method, and what each store was asked</a>.</p>${storesTable()}<p class="fine">Under a person erased, what the store then needs to take the bytes off its disk: a checkpoint of its log for SQLite, a vacuum and a checkpoint for PostgreSQL, a scavenge for KurrentDB, which was EventStoreDB. Skelpy seals what is a person's with their key and deletes the key.</p>`
}

// The screens side by side, the second part of step E5 (docs/compare.md): the pages of Skelpy beside the same pages
// written for React, Vue, and Svelte, in one browser. The numbers are those `compare/pages/table.ts --json` writes,
// each found by its key, and the lines each side wrote. The first sides are Skelpy's, `ours` of them: Skelpy whole,
// the screens step E6 compiles to JavaScript as a Skelpy server sends them, and the same screens taken alone on the
// server of the three.
const screens = compare.screens
const ours = (place) => place < screens.ours
const SCREENS = `${DOCS}/compare.md#the-screens-side-by-side`
const ofScreen = (program, key) => screens.programs.find((one) => one.program === program).rows.find((row) => row.key === key).values
const sided = (values, times = 1) => values.map((value, place) => ({ name: screens.sides[place], amount: value * times, me: ours(place) }))
const withUnit = (unit) => (amount) => `${amount.toLocaleString('en')} ${unit}`
function screenLanes() {
  const written = screens.sides.map((_, place) => Object.values(screens.lines).reduce((sum, lines) => sum + lines[place], 0))
  const [reached, sent, worked] = [ofScreen('booking', 'change_0_last_ms'), ofScreen('teams', 'first_kb'), ofScreen('teams', 'change_1_thread_us')]
  return `<ol class="bars bars--race" aria-label="Skelpy, and Skelpy Front alone, beside React, Vue, and Svelte: the lines written for three screens, the time from a click to every other window, what a first visit downloads, and the work of a window for one changed row">${[
    drawn('The lines written for the screens of three programs, the socket with them', sided(written), `${counted(written[0])} lines, none for the socket`, withUnit('lines')),
    drawn('From a click in one window to the last of seven others, painted', sided(reached, 1000), `<b>${reached[0]}</b> ms on bookings, with its server`),
    drawn('Everything a first visit downloads', sided(sent), `<b>${sent[1]}</b> KB alone, ${sent[0]} with its server`, withUnit('KB')),
    drawn('One row changed in a list of a hundred: the main thread of a window that shows it', sided(worked), `<b>${+(worked[1] / 1000).toPrecision(3)}</b> ms of work alone`),
  ].join('')}</ol>`
}
// Every measure of the screens, a table for each program, as the document says them.
function screensTable() {
  const head = screens.sides.map((name, place) => `<th scope="col"${ours(place) ? ' class="me"' : ''}>${escape(name)}</th>`).join('')
  return screens.programs
    .map(({ program, rows }) => {
      const body = rows
        .map(({ name, values }) => `<tr><th scope="row">${escape(name[0].toUpperCase() + name.slice(1))}</th>${values.map((value, place) => `<td${ours(place) ? ' class="me"' : ''}><b>${value == null ? '' : value.toLocaleString('en')}</b></td>`).join('')}</tr>`)
        .join('')
      return `<h3 class="races__rest">Every number of ${escape(program)}</h3><div class="scroll"><table class="table table--raced"><thead><tr><th scope="col">Middle of three runs</th>${head}</tr></thead><tbody>${body}</tbody></table></div>`
    })
    .join('')
}
const screensFine = `Each line fills in its true share of the longest, the middle of three runs on ${screens.when} in ${screens.browser}. A page of a framework is served by the Node.js port with PostgreSQL and a page of Skelpy by Skelpy, so the time from a click to another window has each server in it. Skelpy Front alone is the same screens compiled to JavaScript, in a page of that Node.js port, with no Skelpy server: what feeds its screens there is written by hand today, and is in its lines. The line of Skelpy is the same compiled screens as a server that <code>skelpy build</code> makes sends them, with the connection of Skelpy in the page.`
function screensRaced() {
  return `${screenLanes()}<p class="fine">${screensFine} <a href="${SCREENS}">The method, how each page is written, and what the three do not do</a>.</p>${screensTable()}<p class="fine">The time of a main thread is the browser's own count of it, with script, style, layout, and paint. The phone is a network of 1.6 Mbit/s and a processor four times slower, as Lighthouse tries a page.</p>`
}

// How fast a piece runs beside the others: the back end and the store were raced, and their pages draw it. The others
// have not been, and their pages say so in words: what will be measured, against whom, and that no number is drawn
// until one exists.
const pieceNames = { language: 'The language', ...Object.fromEntries(modules.map(({ path, name }) => [path.slice(0, -1), `Skelpy ${name}`])) }
const list = (names) => `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`
const ran = ['backend', 'database', 'frontend']
function race(piece) {
  if (piece === 'backend') {
    return `<div class="ran"><h3>Raced, ${raced.when}</h3><p>The table above is about what comes in the box. This is how fast it runs: the same program written again by hand on each stack, the same checks passed by all four, and one load on one machine. Every number is published, the ones we lose too.</p>${lanes(raced.programs.slice(0, 1))}<p class="fine">The time a thousand visits took with ${raced.shown} guests at once, the middle of three runs. <a href="${BASE}performance/#race">All three programs →</a> <a href="${METHOD}">How it was measured →</a></p></div>`
  }
  if (piece === 'database') {
    return `<div class="ran"><h3>Raced, ${stores.when}</h3><p>The table above is about what comes in the box. This is how fast it runs: the same events written, the same event read, and the same person erased, in each store, with every answer on the disk before it counts. Every number is published, the ones we lose too.</p>${storeLanes()}<p class="fine">${storesFine} <a href="${BASE}performance/#stores">Every number →</a> <a href="${STORES}">How it was measured →</a></p></div>`
  }
  if (piece === 'frontend') {
    return `<div class="ran"><h3>Raced, ${screens.when}</h3><p>The table above is about what comes in the box. This is how it runs: the same three screens written again for React, Vue, and Svelte, the same 36 actions checked on every page, and one browser. Every number is published, the ones we lose too.</p>${screenLanes()}<p class="fine">${screensFine} <a href="${BASE}performance/#screens">Every number →</a> <a href="${SCREENS}">How it was measured →</a></p></div>`
  }
  const { with: others, race: measures } = compare.pieces[piece]
  return `<div class="soon"><p class="soon__state">Not measured yet</p><div><h3>Speed against ${escape(list(others))}</h3><p>The table above is about what comes in the box. How fast it runs beside the others is a race nobody has run, so there is no number to show you here, and we will not draw one we did not measure. When it is run, on one machine and under one load, this is what gets measured. Every number is published, the ones we lose too.</p><ul class="ticks">${measures.map((what) => `<li>${escape(what)}</li>`).join('')}</ul><p><a href="${BASE}performance/">What is measured today →</a></p></div></div>`
}
// The widest gap among them, in parts a page lays out as it likes: how many times faster, what was measured, the time
// before and the time now.
function record(part) {
  const { what, before, now, under } = compare.measured.reduce((best, one) => (one.before / one.now > best.before / best.now ? one : best))
  const times = Math.round(before / now)
  if (part === 'x') return `${under ? 'over ' : ''}<b data-count="${times}">${times.toLocaleString('en')}</b>× faster`
  if (part === 'what') return escape(what)
  if (part === 'before') return time(before)
  if (part === 'now') return `${under ? 'under ' : ''}${time(now)}`
  throw new Error(`no part ${part} of the record`)
}
function races() {
  const rows = Object.entries(compare.pieces).filter(([piece]) => !ran.includes(piece)).map(([piece, { with: others, race: measures }]) => `<tr><th scope="row"><a href="${BASE}${piece}/">${pieceNames[piece]}</a></th><td>${escape(list(others))}</td><td><ul>${measures.map((what) => `<li>${escape(what)}</li>`).join('')}</ul></td><td><span class="tag">Not run yet</span></td></tr>`).join('')
  return `${lanes(raced.programs)}<p class="fine">The time a thousand visits took with ${raced.shown} visitors at once, the middle of three runs on ${raced.when}. Each line fills in its true share of the slowest. One machine, four shared cores, the load running beside the servers. <a href="${METHOD}">The method, the machine, and what the other three do not do</a>.</p>${racedTable()}<p class="fine">Under each number, the processor one visit cost and the memory held when the run ended, PostgreSQL counted with the stacks that use it.</p><h3 class="races__rest">The races still to run</h3><div class="scroll"><table class="table"><thead><tr><th>Piece</th><th>Beside</th><th>What is measured</th><th>State</th></tr></thead><tbody>${rows}</tbody></table></div><p class="fine">Same machine, same load, the method and every number published, the ones we lose too. <a href="${BASE}roadmap/#stage-e">Stage E of the roadmap</a>.</p>`
}

const time = (micros) => (micros >= 1e6 ? `${+(micros / 1e6).toPrecision(3)} s` : micros >= 1000 ? `${+(micros / 1000).toPrecision(3)} ms` : `${+micros.toPrecision(3)} µs`)

// What Skelpy measured of itself, before a change and after it, as the changelog says it. Each pair is drawn to its
// own scale: the long bar is the time before. A gap of twice or more is said in times, a smaller one in the part of
// the time it took away, since "1× faster" says nothing. A page asks for all of them, or for some by their place in the list,
// `2`, `3-4`, or `6,4,8-9`, in the order it names them.
function measured(which) {
  const all = compare.measured
  const places = (which ?? `1-${all.length}`).split(',').flatMap((part) => {
    const [from, to = from] = part.split('-').map(Number)
    if (!(from >= 1 && to >= from && to <= all.length)) throw new Error(`no measure ${part} among ${all.length}`)
    return Array.from({ length: to - from + 1 }, (_, at) => from + at)
  })
  return `<ol class="bars" aria-label="Skelpy measured against itself, before and after a change">${places
    .map((place) => all[place - 1])
    .map(({ what, before, now, under }) => {
      const [gap, unit] = before / now >= 2 ? [Math.round(before / now), '× faster'] : [Math.round((1 - now / before) * 100), '% less time']
      return `<li data-lit style="--to:${+((now / before) * 100).toPrecision(2)}%;--k:${+(now / before).toPrecision(2)}"><i class="node"></i><p class="bars__what">${escape(what)}</p><div class="bars__was"><i></i><span>${time(before)} before</span></div><div class="bars__now"><i></i><span>${under ? 'under ' : ''}${time(now)} now</span></div><p class="bars__x">${under ? 'over ' : ''}<b data-count="${gap}">${gap.toLocaleString('en')}</b>${unit}</p></li>`
    })
    .join('')}</ol>`
}

// `coming` is a tag until the piece is built and nothing after; `state` says which of the two it is.
function tag(piece, how = 'coming') {
  if (!(piece in pieces)) throw new Error(`no piece is named ${piece}`)
  if (!pieces[piece].every((id) => steps.get(id).done)) return '<span class="coming">Coming</span>'
  return how === 'state' ? '<span class="coming coming--built">Built</span>' : ''
}

// The four modules as four stops on one line, which is Skelpy One. A module's own page marks its stop.
function stops(here) {
  if (here && !modules.some(({ id }) => id === here)) throw new Error(`no module is named ${here}`)
  const each = modules
    .map(({ id, path, name, holds, piece }) => `<li${id === here ? ' class="is-here"' : ''}><a href="${BASE}${path}"${id === here ? ' aria-current="page"' : ''}><b><span class="vh">Skelpy </span>${name}</b><span>${holds}</span></a>${piece ? tag(piece) : ''}</li>`)
    .join('')
  return `<nav class="mods rise__b" aria-label="The four modules of Skelpy One"><a class="mods__one" href="${BASE}adopt/">Skelpy One</a><ol>${each}</ol></nav>`
}

function fill(html) {
  return html
    .replace(/\{\{compare:(\w+)\}\}/g, (_, piece) => matrix(piece))
    .replace(/\{\{race:(\w+)\}\}/g, (_, piece) => race(piece))
    .replace(/\{\{tally:(\w+)\}\}/g, (_, piece) => tally(piece))
    .replace(/\{\{record:(\w+)\}\}/g, (_, part) => record(part))
    .replace(/\{\{races\}\}/g, races)
    .replace(/\{\{stores\}\}/g, storesRaced)
    .replace(/\{\{screens\}\}/g, screensRaced)
    .replace(/\{\{measured(?::([\d,-]+))?\}\}/g, (_, which) => measured(which))
    .replace(/\{\{modules(?::(\w+))?\}\}/g, (_, here) => stops(here))
    .replace(/\{\{(coming|state):(\w+)\}\}/g, (_, how, piece) => tag(piece, how))
    .replaceAll('{{base}}', BASE)
    .replaceAll('{{repo}}', REPO)
    .replaceAll('{{docs}}', DOCS)
    .replaceAll('{{version}}', version)
}

const text = (html) => html.replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim()

function page(file) {
  const source = readFileSync(join(here, 'pages', file), 'utf8')
  const end = source.indexOf('-->')
  const meta = JSON.parse(source.slice(4, end))
  return { ...meta, body: blocks(fill(source.slice(end + 3))) }
}

// What a search engine reads of a page beside its words.
function data(one) {
  const url = ORIGIN + BASE + one.path
  const graph = []
  if (one.path === '') {
    graph.push(
      { '@type': 'WebSite', name: 'Skelpy', url },
      {
        '@type': 'SoftwareApplication',
        name: 'Skelpy',
        description: one.description,
        url,
        applicationCategory: 'DeveloperApplication',
        applicationSubCategory: 'Programming language',
        operatingSystem: 'Linux, macOS, Windows',
        softwareVersion: version,
        license: `${REPO}/blob/main/LICENSE`,
        downloadUrl: `${REPO}/releases/latest`,
        codeRepository: REPO,
        offers: { '@type': 'Offer', price: '0', priceCurrency: 'USD' },
      },
    )
    const asked = [...one.body.matchAll(/<details[^>]*><summary>([\s\S]*?)<\/summary>([\s\S]*?)<\/details>/g)]
    if (asked.length) {
      // A label of a piece that is not built yet is a mark on the page. Read as text it says so in words.
      const answered = (answer) => text(answer.replace(/<span class="coming">[^<]*<\/span>/g, '(not built yet)'))
      graph.push({
        '@type': 'FAQPage',
        mainEntity: asked.map(([, question, answer]) => ({ '@type': 'Question', name: text(question), acceptedAnswer: { '@type': 'Answer', text: answered(answer) } })),
      })
    }
  } else {
    graph.push(
      { '@type': 'TechArticle', headline: one.title, description: one.description, url, image: `${ORIGIN}${BASE}assets/og.png`, about: { '@type': 'ComputerLanguage', name: 'Skelpy', url: ORIGIN + BASE }, author: { '@type': 'Organization', name: 'Skelpy', url: ORIGIN + BASE } },
      {
        '@type': 'BreadcrumbList',
        itemListElement: [
          { '@type': 'ListItem', position: 1, name: 'Skelpy', item: ORIGIN + BASE },
          { '@type': 'ListItem', position: 2, name: one.crumb ?? one.title, item: url },
        ],
      },
    )
  }
  return JSON.stringify({ '@context': 'https://schema.org', '@graph': graph }).replace(/</g, '\\u003c')
}

// The mark is an S drawn as one line through three levels: the stack, made one piece. The logo is the name.
const mark = (size) => `<svg viewBox="0 0 32 32" width="${size}" height="${size}" aria-hidden="true"><rect width="32" height="32" rx="7" fill="#0b5cff"/><path d="M22.5 9.5H10.5v6.5h11v6.5H9.5" fill="none" stroke="#fff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/></svg>`

// The style and the script are asked for by the hash of their bytes, so a page never meets the file of another day.
const stamp = (name) => createHash('sha256').update(readFileSync(join(here, 'assets', name))).digest('hex').slice(0, 10)
const css = `${BASE}assets/site.css?v=${stamp('site.css')}`
const js = `${BASE}assets/site.js?v=${stamp('site.js')}`

// Before the first paint a page learns whether it may move: `js` when a script runs, `m` and `wired` when the reader
// has not asked for less motion. `wired` leaves again if the script that draws the line never starts.
const before = `(function(c){c.add('js');if(!matchMedia('(prefers-reduced-motion: reduce)').matches){c.add('m');c.add('wired');setTimeout(function(){if(!window.__wireOK)c.remove('wired')},4000)}})(document.documentElement.classList)`

function frame(one) {
  const url = ORIGIN + BASE + one.path
  const link = ([path, name], said = name) => `<a href="${BASE}${path}"${path === one.path ? ' aria-current="page"' : ''}>${said}</a>`
  const [language, ...rest] = base
  const four = modules.map(({ path, name }) => [path, name])
  const links = `${link(language)}<span class="nav__one" role="group" aria-labelledby="nav-one"><b id="nav-one">Skelpy One</b>${four.map(([path, name]) => link([path, name], `<span class="vh">Skelpy </span>${name}`)).join('')}</span>${[...rest, ...after].map((to) => link(to)).join('')}`
  const sheet = `${link(language)}<div class="sheet__one" role="group" aria-labelledby="sheet-one"><p id="sheet-one"><b>Skelpy One</b> four modules, one program</p>${modules.map(({ path, name, holds }) => link([path, name], `<b><span class="vh">Skelpy </span>${name}</b><span>${holds}</span>`)).join('')}</div>${[...rest, ...after].map((to) => link(to)).join('')}`
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escape(one.title)}</title>
<meta name="description" content="${escape(one.description)}">
${one.hidden ? '<meta name="robots" content="noindex">' : `<link rel="canonical" href="${url}">`}
<meta name="theme-color" content="#ffffff">
<meta property="og:type" content="${one.path === '' ? 'website' : 'article'}">
<meta property="og:site_name" content="Skelpy">
<meta property="og:title" content="${escape(one.title)}">
<meta property="og:description" content="${escape(one.description)}">
<meta property="og:url" content="${url}">
<meta property="og:image" content="${ORIGIN}${BASE}assets/og.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="Skelpy. Change it once. Every screen already knows.">
<meta name="twitter:card" content="summary_large_image">
<link rel="icon" href="${BASE}assets/favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="${BASE}assets/icon.png">
<link rel="preload" href="${BASE}assets/fonts/bricolage-grotesque.woff2" as="font" type="font/woff2" crossorigin>
<link rel="preload" href="${BASE}assets/fonts/figtree.woff2" as="font" type="font/woff2" crossorigin>
<link rel="stylesheet" href="${css}">
<script>${before}</script>
<script src="${js}" defer></script>
<script type="application/ld+json">${data(one)}</script>
</head>
<body class="${one.path === '' ? 'home' : 'p-' + one.path.replace(/\W/g, '')}">
<a class="skip" href="#main">Skip to the page</a>
<header class="nav" id="nav">
<div class="nav__in">
<a class="brand" href="${BASE}" aria-label="Skelpy, home">${mark(28)}<span>Skelpy</span></a>
<nav class="nav__links" aria-label="Skelpy">${links}</nav>
<div class="nav__end"><a class="nav__gh" href="${REPO}">GitHub</a><a class="btn btn--s" href="${BASE}install/">Install</a><button class="nav__menu" type="button" aria-expanded="false" aria-controls="sheet" id="menu-open"><svg viewBox="0 0 24 24" width="24" height="24" aria-hidden="true"><path d="M4 7h16M4 12h16M4 17h16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg><span class="vh">Menu</span></button></div>
</div>
</header>
<div class="sheet" id="sheet" hidden>
<div class="sheet__top"><a class="brand" href="${BASE}">${mark(28)}<span>Skelpy</span></a><button class="nav__menu" type="button" id="menu-close"><svg viewBox="0 0 24 24" width="24" height="24" aria-hidden="true"><path d="M6 6l12 12M18 6L6 18" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg><span class="vh">Close the menu</span></button></div>
<nav class="sheet__links" aria-label="Skelpy">${sheet}</nav>
<div class="sheet__end"><a class="btn" href="${BASE}install/">Install Skelpy</a><a class="btn btn--ghost" href="${REPO}">GitHub</a></div>
</div>
<main id="main">${one.body}</main>
<footer class="foot">
<div class="wrap">
<div class="foot__cols">
<div class="foot__about"><a class="brand" href="${BASE}">${mark(28)}<span>Skelpy</span></a><p>One program for the screen, the server, the data, and the device. Open source, under the MIT licence.</p></div>
<div><h2>Skelpy One</h2>${four.map(([path, name]) => link([path, `Skelpy ${name}`])).join('')}${link(['adopt/', 'Take one module'])}</div>
<div><h2>In every module</h2>${link(['language/', 'The language'])}${rest.map((to) => link(to)).join('')}</div>
<div><h2>Learn</h2><a href="${BASE}install/">Install</a><a href="${DOCS}/guide.md">Guide</a><a href="${DOCS}/reference.md">Reference</a><a href="${DOCS}/errors.md">Every mistake, fixed</a><a href="${DOCS}/spec/grammar.md">Grammar</a></div>
<div><h2>Project</h2><a href="${REPO}">GitHub</a><a href="${REPO}/releases/latest">Release ${version}</a><a href="${REPO}/blob/main/CHANGELOG.md">Changelog</a><a href="${BASE}roadmap/">Roadmap</a><a href="${REPO}/blob/main/CONTRIBUTING.md">Contribute</a></div>
</div>
<p class="fine">Skelpy ${version}. A piece marked <span class="coming">Coming</span> is a step of the <a href="${BASE}roadmap/">roadmap</a> that is not built yet.</p>
</div>
</footer>
<div class="pill" id="pill" role="group" aria-label="The value every page of this site shares"><code>stock = <b class="num" data-stock>5</b></code><button type="button" data-buy="the pill">buy</button><button type="button" data-reset hidden>start again</button></div>
<p class="toast" id="toast" role="status" aria-live="polite" hidden></p>
</body>
</html>
`
}

rmSync(out, { recursive: true, force: true })
mkdirSync(out, { recursive: true })
cpSync(join(here, 'assets'), join(out, 'assets'), { recursive: true })

// A line of a document, as a line of a page.
function inline(words, file) {
  return escape(words)
    .replace(/`([^`]+)`/g, '<code>$1</code>')
    .replace(/\[([^\]]+)\]\(([^)]+)\)/g, (_, said, to) => `<a href="${/^https?:/.test(to) ? to : to.startsWith('#') ? `${DOCS}/${file}${to}` : to.startsWith('../') ? `${REPO}/blob/main/${to.slice(3)}` : `${DOCS}/${to}`}">${said}</a>`)
    .replace(/\*\*([^*]+)\*\*/g, '<b>$1</b>')
    .replace(/\*([^*]+)\*/g, '<em>$1</em>')
}

// The first sentence of a paragraph: a full stop inside code or brackets does not end it.
function first(words) {
  let code = false
  let depth = 0
  for (let at = 0; at < words.length; at++) {
    const here = words[at]
    if (here === '`') code = !code
    else if (code) continue
    else if (here === '(' || here === '[') depth++
    else if (here === ')' || here === ']') depth--
    else if (here === '.' && depth <= 0 && at > 30 && words[at + 1] === ' ') return words.slice(0, at + 1)
  }
  // a paragraph that only opens a list ends where the list would begin
  return words.replace(/:$/, '.')
}

// The page of the roadmap: the foundation stage by stage, on the line of the page, then the phases that came before
// it. The line is blue as far as the work has gone, and pale from the next step on.
function roadmap() {
  const all = [...steps.values()]
  const done = all.filter((step) => step.done).length
  const next = all.find((step) => !step.done)
  let reached = false
  let bead = 0
  const plan = []
  const stages = foundation
    .split(/^## /m)
    .filter((part) => part.startsWith('Stage '))
    .map((part) => {
      const [, letter, name] = /^Stage ([A-J])\. (.+)/.exec(part)
      const body = part.slice(part.indexOf('\n')).trim()
      const opening = body.split('\n\n')[0]
      const told = new Map([...body.matchAll(/^\*\*([A-J]\d+)\. .+?\.\*\* (.*)$/gm)].map(([, id, words]) => [id, words.split(' *Done when:*')[0]]))
      const mine = all.filter((step) => step.id.startsWith(letter))
      const made = mine.filter((step) => step.done).length
      const state = made === mine.length ? 'done' : reached ? 'todo' : 'now'
      if (state === 'now') reached = true
      plan.push(`<a class="plan__st plan__st--${state}" href="#stage-${letter.toLowerCase()}" aria-label="Stage ${letter}, ${escape(name)}: ${made} of ${mine.length} done"><b>${letter}</b><span>${mine.map((step) => `<i class="${step.done ? 'done' : step === next ? 'up' : ''}" style="--i:${bead++}"></i>`).join('')}</span></a>`)
      const lines = mine
        .map((step) => {
          const words = told.get(step.id)
          const tag = step.done ? `<span class="tag">Done${step.day ? ` · ${step.day}` : ''}</span>` : step === next ? '<span class="tag tag--up">Next up</span>' : ''
          return `<li data-lit data-mark="${step.id}" class="${step.done ? 'done' : step === next ? 'up' : 'todo'}"><i class="node"></i><i class="wa wa--l" data-wire="main"${step === next ? ' data-gate="stop"' : ''}></i><div><h4><b>${step.id}</b> ${inline(step.name)}</h4>${words ? `<p>${inline(step.done ? first(words) : words, 'foundation-roadmap.md')}</p>` : ''}</div>${tag}</li>`
        })
        .join('')
      const label = { done: 'Done', now: 'We are here', todo: 'To come' }[state]
      return `<article class="stage stage--${state}" id="stage-${letter.toLowerCase()}"><header><span class="stage__l">${letter}</span><div><h3>${escape(name)}</h3>${/^[*\d]/.test(opening) ? '' : `<p>${inline(opening, 'foundation-roadmap.md')}</p>`}</div><p class="stage__n"><b>${made}</b> / ${mine.length}<small>${label}</small></p></header><ol class="steps steps--road">${lines}</ol></article>`
    })
    .join('')

  const road = read('roadmap.md')
  const phases = road
    .split(/^## /m)
    .filter((part) => part.startsWith('Phase '))
    .map((part) => {
      const [, number, name] = /^Phase (\d+)\. (.+)/.exec(part)
      const lines = [...part.matchAll(/^\*\*(\d+\.\d+) (.+?)\.\*\* (.*)$/gm)].map(([, id, title, words]) => {
        const out = /^.{0,60}?eleased\b.{0,40}?(\d+\.\d+\.\d+)/.exec(words)?.[1]
        const built = /^Built on/.test(words)
        const tag = out ? `<span class="tag">Released in ${out}</span>` : built ? '<span class="tag tag--up">Built, in the next release</span>' : '<span class="tag tag--up">To come</span>'
        return { open: !out, html: `<li class="${out ? 'done' : built ? 'up' : 'todo'}"><i class="node"></i><div><h4><b>${id}</b> ${inline(title)}</h4>${out ? '' : `<p>${inline(first(words), 'roadmap.md')}</p>`}</div>${tag}</li>` }
      })
      const open = lines.filter((line) => line.open).length
      const count = lines.length ? `<p class="stage__n"><b>${lines.length - open}</b> / ${lines.length}<small>${open ? 'Open' : 'Released'}</small></p>` : `<p class="stage__n"><b>${done}</b> / ${all.length}<small>The foundation</small></p>`
      const body = lines.length ? `<ol class="steps steps--road steps--past">${lines.map((line) => line.html).join('')}</ol>` : `<ol class="steps steps--road steps--past"><li class="up"><i class="node"></i><div><h4>Its steps are the foundation, stage by stage, <a href="#stage-a">above</a>.</h4></div></li></ol>`
      return `<article class="stage stage--${lines.length && !open ? 'done' : 'now'}"><header><span class="stage__l">${number}</span><div><h3>${inline(name)}</h3></div>${count}</header>${body}</article>`
    })
    .join('')
  const later = [...(road.split(/^## Not now\n/m)[1] ?? '').split(/^## /m)[0].matchAll(/^- (.*)$/gm)].map(([, words]) => `<li>${inline(words, 'roadmap.md')}</li>`).join('')

  const share = Math.round((done / all.length) * 100)
  return {
    path: 'roadmap/',
    crumb: 'Roadmap',
    title: 'Skelpy roadmap: what is built and what comes next',
    description: `The whole plan of Skelpy, stage by stage: ${done} of ${all.length} steps of the foundation are done. See what each step adds, when it was finished, and what comes next.`,
    body: `<section class="hero hero--page hero--road">
  <div class="wrap"><div class="in">
    <div class="hero__say">
      <h1 class="rise is-in"><span class="rise__l">${done} of ${all.length} steps.</span> <span class="rise__l">All in the open.</span></h1>
      <p class="lead rise__b">A language is built in an order, and here is ours: every step, what it adds, the day it was done, and what comes after. This page is made from <a href="${DOCS}/foundation-roadmap.md">the roadmap in the repository</a> each time the site is built, so it is never behind the work.</p>
    </div>
    <div class="plan rise__b">
      <p class="plan__cap">${done} of ${all.length} steps done, ${share} percent. Each bead is a step, each group a stage.</p>
      <div class="plan__row">${plan.join('')}</div>
      <p class="plan__next">${next ? `<b>Next up: ${next.id}, ${inline(next.name)}.</b> The line below is blue as far as the work has gone, and it names the step it is passing.` : '<b>The foundation is built.</b>'}</p>
      <i class="wa wa--l" data-wire="main" style="top:100%"></i>
    </div>
  </div></div>
</section>
<section class="sec road" id="foundation">
  <div class="wrap"><div class="in">
    <i class="wa wa--l" data-wire="main" data-cut style="top:0"></i>
    <div class="head head--split ind rise"><h2 class="rise__l">Ten stages, from the ground to machine code.</h2><p class="lead rise__b">Skelpy in Rust, on a runtime of its own, for any client. A step is done when its tests hold on Linux and Windows, and not before.</p></div>
    <div class="stages">${stages}</div>
    <i class="wa wa--l" data-wire="main" style="top:100%"></i>
  </div></div>
</section>
<section class="sec past" id="before">
  <div class="wrap"><div class="in">
    <div class="head head--split ind rise"><h2 class="rise__l">The phases that brought Skelpy here.</h2><p class="lead rise__b">The first roadmap, phase by phase. What a release holds is closed, and what is still open says where it stands.</p></div>
    <div class="stages">${phases}</div>
    ${later ? `<div class="later ind"><h3>Not now</h3><ul class="ticks">${later}</ul></div>` : ''}
  </div></div>
</section>
<section class="sec onward">
  <div class="wrap"><div class="in ind">
    <h2>Built in the open. Come and build.</h2>
    <div class="acts"><a class="btn" href="${BASE}install/">Install Skelpy</a><a class="btn btn--ghost" href="${REPO}">The code on GitHub</a></div>
  </div></div>
</section>`,
  }
}

const pages = [...readdirSync(join(here, 'pages')).filter((file) => file.endsWith('.html')).map(page), roadmap()]
for (const one of pages) {
  const file = one.path.endsWith('.html') ? one.path : join(one.path, 'index.html')
  mkdirSync(dirname(join(out, file)), { recursive: true })
  writeFileSync(join(out, file), frame(one))
}

const today = new Date().toISOString().slice(0, 10)
const listed = pages.filter((one) => !one.hidden).sort((a, b) => a.path.localeCompare(b.path))
writeFileSync(
  join(out, 'sitemap.xml'),
  `<?xml version="1.0" encoding="UTF-8"?>\n<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n${listed.map((one) => `<url><loc>${ORIGIN}${BASE}${one.path}</loc><lastmod>${today}</lastmod></url>`).join('\n')}\n</urlset>\n`,
)
writeFileSync(join(out, 'robots.txt'), `User-agent: *\nAllow: /\n\nSitemap: ${ORIGIN}${BASE}sitemap.xml\n`)
console.log(`${pages.length} pages in ${out}`)
