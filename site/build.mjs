#!/usr/bin/env node
// Builds the site of Skelpy, which GitHub Pages serves: `node site/build.mjs [folder]`. It needs nothing installed
// but Node. A page is a file of `pages/`, whose first line says its address, its title, and its description; the
// frame around it, the colours of its code, the sitemap, and what a search engine reads are made here, once.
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
const pieces = {
  protocol: ['G1'], // the protocol of data
  clients: ['G2', 'G3'], // the client library, and the clients made from a program
  offline: ['G4'],
  native: ['H1', 'H2'], // native functions and native systems
  library: ['H3'], // the runtime as a library
  tools: ['I1', 'I2'], // the language server, the formatter, and the debugger that replays
  e1: ['E1'], // the steps of the fast runtime
  e2: ['E2'],
  e3: ['E3'],
  machine: ['J1'],
}

// The version of the last release is written once, in Cargo.toml.
const version = /^\[workspace\.package\][^[]*?^version = "([^"]+)"/ms.exec(readFileSync(join(here, '..', 'Cargo.toml'), 'utf8'))[1]

const nav = [
  ['language/', 'Language'],
  ['frontend/', 'Front end'],
  ['backend/', 'Back end'],
  ['database/', 'Database'],
  ['native/', 'Devices'],
  ['privacy/', 'Privacy'],
  ['ai/', 'AI'],
  ['performance/', 'Speed'],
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

// `<code-block lang="sky" title="life.sky">` holds a program as it is written, with no character escaped.
function blocks(html) {
  return html.replace(/<code-block lang="(\w+)"(?: title="([^"]*)")?(?: class="([^"]*)")?>\n?([\s\S]*?)\s*<\/code-block>/g, (_, lang, title, extra, code) => {
    const bar = title ? `<figcaption><i></i><i></i><i></i><span>${escape(title)}</span></figcaption>` : ''
    return `<figure class="code${extra ? ' ' + extra : ''}">${bar}<pre><code class="lang-${lang}">${colour(code, lang)}</code></pre></figure>`
  })
}

// The comparisons of each piece and the measures the changelog gives are written once, in compare.json.
const compare = JSON.parse(readFileSync(join(here, 'compare.json'), 'utf8'))
const cell = { yes: ['yes', 'Built in'], add: ['add', 'Add-on'], no: ['no', 'No'] }

// How many rows of a piece's table each tool has in the box, drawn in a form of its own for each piece.
const forms = { language: 'dots', frontend: 'towers', backend: 'rings', database: 'bars' }
function score(piece) {
  const { with: others, rows } = compare.pieces[piece]
  const one = (name, at) => {
    const cells = rows.map(([, ...values]) => values[at])
    const has = cells.filter((value) => value === 'yes').length
    const marks = cells.map((value, row) => `<i class="${cell[value]?.[0] ?? 'add'}" style="--j:${row}"></i>`).join('')
    return `<li${at ? '' : ' class="me"'} style="--v:${has};--n:${rows.length};--i:${at}"><b>${escape(name)}</b><span>${marks}</span><strong>${has}<small>of ${rows.length} in the box</small></strong></li>`
  }
  return `<ol class="score ${forms[piece]} reveal" aria-label="How many of these ${rows.length} come built in">${['Skelpy', ...others].map(one).join('')}</ol>`
}

// A piece beside three others, row by row.
function matrix(piece) {
  const { with: others, rows } = compare.pieces[piece]
  const head = ['Skelpy', ...others].map((name, at) => `<th scope="col"${at ? '' : ' class="me"'}>${escape(name)}</th>`).join('')
  const body = rows
    .map(([what, ...cells], row) => `<tr style="--i:${row}"><th scope="row">${escape(what)}</th>${cells.map((value, at) => `<td class="${cell[value]?.[0] ?? 'add'}${at ? '' : ' me'}">${escape(cell[value]?.[1] ?? value)}</td>`).join('')}</tr>`)
    .join('')
  return `${score(piece)}<div class="scroll reveal"><table class="matrix"><thead><tr><td></td>${head}</tr></thead><tbody>${body}</tbody></table></div><p class="fine reveal">${escape(compare.legend)}</p>`
}

// How fast a piece runs beside the others has not been measured, and the page says so in words: what will be measured,
// against whom, and that no number is drawn until one exists.
const pieceNames = { language: 'The language', frontend: 'The front end', backend: 'The back end', database: 'The database' }
const list = (names) => `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`
function race(piece) {
  const { with: others, race: measures } = compare.pieces[piece]
  return `<div class="soon reveal"><p class="state">Not measured yet</p><div><h3>Speed against ${escape(list(others))}</h3><p>The table above is about what comes in the box. How fast it runs beside the others is a race nobody has run, so there is no number to show you here, and we will not draw one we did not measure. When it is run, on one machine and under one load, this is what gets measured. Every number is published, the ones we lose too.</p><ul>${measures.map((what) => `<li>${escape(what)}</li>`).join('')}</ul><a href="${BASE}performance/">What is measured today →</a></div></div>`
}
function races() {
  const rows = Object.entries(compare.pieces).map(([piece, { with: others, race: measures }]) => `<tr><th scope="row"><a href="${BASE}${piece}/">${pieceNames[piece]}</a></th><td>${escape(list(others))}</td><td><ul>${measures.map((what) => `<li>${escape(what)}</li>`).join('')}</ul></td><td><span class="tag next">Not run yet</span></td></tr>`).join('')
  return `<div class="scroll reveal"><table class="table start"><thead><tr><th>Piece</th><th>Beside</th><th>What is measured</th><th>State</th></tr></thead><tbody>${rows}</tbody></table></div><p class="fine reveal">Same machine, same load, the method and every number published, the ones we lose too. <a href="${BASE}roadmap/#stage-e">Stage E of the roadmap</a>.</p>`
}

const time = (micros) => (micros >= 1000 ? `${+(micros / 1000).toPrecision(3)} ms` : `${micros} µs`)

// What Skelpy measured of itself, before a change and after it, as the changelog says it.
function measured(most) {
  return `<div class="bars">${compare.measured
    .slice(0, most)
    .map(({ what, before, now, under }, at) => {
      const times = Math.round(before / now)
      return `<figure class="gauge reveal" style="--i:${at}"><figcaption>${escape(what)}<b>${under ? 'over ' : ''}<span data-count="${times}">${times.toLocaleString('en')}</span>× faster</b></figcaption><div class="was"><i></i><span>${time(before)} before</span></div><div class="is"><i style="--to:${Math.max(0.6, (now / before) * 100)}%"></i><span>${under ? 'under ' : ''}${time(now)} now</span></div></figure>`
    })
    .join('')}</div><p class="fine reveal">Measured on Skelpy itself, before and after a change, and written in the <a href="${REPO}/blob/main/CHANGELOG.md">changelog</a> with the change that made it.</p>`
}

// The drawing of each sign a card carries, on a square of 24, in lines.
const icon = {
  'λ': '<path d="M6 4h2l8 16M11.5 11L6 20"/>',
  '&lt;/&gt;': '<path d="M8.5 7L4 12l4.5 5M15.5 7L20 12l-4.5 5"/>',
  '⇄': '<path d="M4 8h15M15 4l4 4-4 4M20 16H5M9 12l-4 4 4 4"/>',
  '◴': '<circle cx="12" cy="12" r="8.5"/><path d="M12 7v5l3.5 2"/>',
  '▣': '<rect x="7" y="3" width="10" height="18" rx="2"/><path d="M11 18h2"/>',
  '⛨': '<path d="M12 3l7 3v5.5c0 4.3-2.9 7.6-7 9.5-4.1-1.9-7-5.2-7-9.5V6z"/><path d="M9 12l2.2 2.2L15 10.5"/>',
  '✓': '<circle cx="12" cy="12" r="8.5"/><path d="M8 12.5l2.8 2.8L16 9.5"/>',
  '≈': '<path d="M3 9c3-3 6 3 9 0s6-3 9 0M3 15c3-3 6 3 9 0s6-3 9 0"/>',
  '∀': '<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="4.5"/><circle cx="12" cy="12" r=".6"/>',
  '⏱': '<circle cx="12" cy="13" r="7.5"/><path d="M12 9v4l2.5 2M9.5 3h5"/>',
  '?': '<circle cx="12" cy="12" r="8.5"/><path d="M9.5 9.5a2.5 2.5 0 114 2c-.9.7-1.5 1.2-1.5 2.5M12 17v.5"/>',
  '¶': '<path d="M7 3h7l4 4v14H7zM14 3v4h4M10 12h5M10 16h5"/>',
  'Δ': '<path d="M12 5l8 14H4z"/>',
  '⚡': '<path d="M13 3L5 13h6l-1 8 8-10h-6z"/>',
  '🛈': '<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5M12 8v.5"/>',
  '◔': '<path d="M5 19v-3M10 19v-7M15 19V8M20 19V4"/>',
  '▦': '<rect x="4" y="4" width="7" height="7" rx="1"/><rect x="13" y="4" width="7" height="7" rx="1"/><rect x="4" y="13" width="7" height="7" rx="1"/><rect x="13" y="13" width="7" height="7" rx="1"/>',
  '▶': '<path d="M4 8l8-4 8 4v8l-8 4-8-4zM4 8l8 4 8-4M12 12v8"/>',
  '∞': '<path d="M4 12a8 8 0 0114-5.3M20 4v4h-4M20 12a8 8 0 01-14 5.3M4 20v-4h4"/>',
  '⌘': '<circle cx="6" cy="6" r="2.5"/><circle cx="18" cy="6" r="2.5"/><circle cx="12" cy="18" r="2.5"/><path d="M8 8l3 7.5M16 8l-3 7.5M8.5 6h7"/>',
  '♥': '<path d="M3 12h4l2.5-6 4 12 2.5-6h5"/>',
  '⇵': '<path d="M7 20V4M7 4L4 7M7 4l3 3M17 4v16M17 20l-3-3M17 20l3-3"/>',
  '§': '<path d="M12 4v16M5 8h14M5 8l-2 6h4zM19 8l-2 6h4zM8 20h8"/>',
  '⤓': '<path d="M12 4v11M7.5 11l4.5 4.5 4.5-4.5M5 20h14"/>',
  '⌫': '<path d="M9 5h11v14H9l-6-7zM12.5 9.5l4.5 5M17 9.5l-4.5 5"/>',
  '◉': '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c3 3 3 14 0 17M12 3.5c-3 3-3 14 0 17"/>',
  '': '<rect x="7" y="3" width="10" height="18" rx="2"/><path d="M11 18h2"/>',
  '{}': '<path d="M9 4c-2 0-3 1-3 3v2c0 1.5-1 3-2 3 1 0 2 1.5 2 3v2c0 2 1 3 3 3M15 4c2 0 3 1 3 3v2c0 1.5 1 3 2 3-1 0-2 1.5-2 3v2c0 2-1 3-3 3"/>',
  '⌁': '<path d="M4 4l16 16M8.5 15.5a5 5 0 017 0M5.5 12.2A9 9 0 019 10M15 10a9 9 0 013.5 2.2"/>',
  '⚙': '<rect x="7" y="7" width="10" height="10" rx="1.5"/><path d="M10 3v4M14 3v4M10 17v4M14 17v4M3 10h4M3 14h4M17 10h4M17 14h4"/>',
  '▤': '<rect x="4" y="5" width="16" height="6" rx="1.5"/><rect x="4" y="13" width="16" height="6" rx="1.5"/><path d="M7.5 8h.5M7.5 16h.5"/>',
  '#': '<path d="M9 4L7 20M17 4l-2 16M4 9h16M3.5 15h16"/>',
  '∑': '<path d="M4 20V10M10 20V4M16 20v-7M21 20H3"/>',
  '&gt;_': '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M7 10l3 2.5L7 15M12.5 15H17"/>',
}
const icons = (html) => html.replace(/<span class="ico">([^<]*)<\/span>/g, (all, sign) => (icon[sign] ? `<span class="ico"><svg viewBox="0 0 24 24" aria-hidden="true">${icon[sign]}</svg></span>` : all))

function fill(html) {
  return html
    .replace(/\{\{compare:(\w+)\}\}/g, (_, piece) => matrix(piece))
    .replace(/\{\{race:(\w+)\}\}/g, (_, piece) => race(piece))
    .replace(/\{\{races\}\}/g, races)
    .replace(/\{\{measured(?::(\d+))?\}\}/g, (_, most) => measured(most ? Number(most) : undefined))
    .replace(/\{\{coming:(\w+)\}\}/g, (_, piece) => {
      if (!(piece in pieces)) throw new Error(`no piece is named ${piece}`)
      return pieces[piece].every((id) => steps.get(id).done) ? '' : '<span class="tag next">Coming</span>'
    })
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
  return { ...meta, body: icons(blocks(fill(source.slice(end + 3)))) }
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
      graph.push({
        '@type': 'FAQPage',
        mainEntity: asked.map(([, question, answer]) => ({ '@type': 'Question', name: text(question), acceptedAnswer: { '@type': 'Answer', text: text(answer) } })),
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
const mark = `<svg class="mark" viewBox="0 0 32 32" aria-hidden="true"><rect width="32" height="32" rx="7" fill="#0b5cff"/><path d="M22.5 9.5H10.5v6.5h11v6.5H9.5" fill="none" stroke="#fff" stroke-width="4" stroke-linecap="round" stroke-linejoin="round"/></svg>`
const logo = `${mark}<b class="word">Skelpy</b>`

function frame(one) {
  const url = ORIGIN + BASE + one.path
  const links = nav.map(([path, name]) => `<a href="${BASE}${path}"${path === one.path ? ' aria-current="page"' : ''}>${name}</a>`).join('')
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escape(one.title)}</title>
<meta name="description" content="${escape(one.description)}">
${one.hidden ? '<meta name="robots" content="noindex">' : `<link rel="canonical" href="${url}">`}
<meta name="theme-color" content="#ffffff" media="(prefers-color-scheme: light)">
<meta name="theme-color" content="#050814" media="(prefers-color-scheme: dark)">
<meta name="color-scheme" content="light dark">
<meta property="og:type" content="${one.path === '' ? 'website' : 'article'}">
<meta property="og:site_name" content="Skelpy">
<meta property="og:title" content="${escape(one.title)}">
<meta property="og:description" content="${escape(one.description)}">
<meta property="og:url" content="${url}">
<meta property="og:image" content="${ORIGIN}${BASE}assets/og.png">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta property="og:image:alt" content="Skelpy. The end of the stack.">
<meta name="twitter:card" content="summary_large_image">
<link rel="icon" href="${BASE}assets/favicon.svg" type="image/svg+xml">
<link rel="apple-touch-icon" href="${BASE}assets/icon.png">
<link rel="stylesheet" href="${BASE}assets/site.css">
<script>document.documentElement.classList.add('js')</script>
<script src="${BASE}assets/site.js" defer></script>
<script type="application/ld+json">${data(one)}</script>
</head>
<body class="${one.path === '' ? 'home' : 'p-' + one.path.replace(/\W/g, '')}">
<a class="skip" href="#main">Skip to the page</a>
<header class="top">
<a class="brand" href="${BASE}" aria-label="Skelpy, home">${logo}</a>
<nav aria-label="The pieces of Skelpy">${links}</nav>
<span class="side"><a class="gh" href="${REPO}" rel="noopener">GitHub</a><a class="btn small" href="${BASE}install/">Install</a></span>
</header>
<main id="main">${one.body}</main>
<footer class="foot">
<div class="cols">
<div><a class="brand" href="${BASE}">${logo}</a><p>One program for the screen, the server, the data, and the device. Open source, under the MIT licence.</p></div>
<div><h2>Pieces</h2>${links}</div>
<div><h2>Learn</h2><a href="${BASE}install/">Install</a><a href="${DOCS}/guide.md">Guide</a><a href="${DOCS}/reference.md">Reference</a><a href="${DOCS}/errors.md">Every mistake, fixed</a><a href="${DOCS}/spec/grammar.md">Grammar</a></div>
<div><h2>Project</h2><a href="${REPO}">GitHub</a><a href="${REPO}/releases/latest">Release ${version}</a><a href="${REPO}/blob/main/CHANGELOG.md">Changelog</a><a href="${BASE}roadmap/">Roadmap</a><a href="${REPO}/blob/main/CONTRIBUTING.md">Contribute</a></div>
</div>
<p class="fine">Skelpy ${version}. A piece marked <span class="tag next">Coming</span> is a step of the <a href="${BASE}roadmap/">roadmap</a> that is not built yet.</p>
</footer>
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
  return words
}

// The page of the roadmap: the foundation stage by stage, then the phases that came before it.
function roadmap() {
  const all = [...steps.values()]
  const done = all.filter((step) => step.done).length
  const next = all.find((step) => !step.done)
  let reached = false
  const stages = foundation
    .split(/^## /m)
    .filter((part) => part.startsWith('Stage '))
    .map((part, index) => {
      const [, letter, name] = /^Stage ([A-J])\. (.+)/.exec(part)
      const body = part.slice(part.indexOf('\n')).trim()
      const opening = body.split('\n\n')[0]
      const told = new Map([...body.matchAll(/^\*\*([A-J]\d+)\. .+?\.\*\* (.*)$/gm)].map(([, id, words]) => [id, words.split(' *Done when:*')[0]]))
      const mine = all.filter((step) => step.id.startsWith(letter))
      const made = mine.filter((step) => step.done).length
      const state = made === mine.length ? 'done' : reached ? 'todo' : 'now'
      if (state === 'now') reached = true
      const lines = mine
        .map((step) => {
          const words = told.get(step.id)
          const mark = step.done ? `<small>Done${step.day ? ` · ${step.day}` : ''}</small>` : step === next ? '<small class="up">Next up</small>' : ''
          return `<li class="${step.done ? 'done' : step === next ? 'up' : ''}"><b>${step.id}</b><div><h4>${inline(step.name)} ${mark}</h4>${words ? `<p>${inline(step.done ? first(words) : words, 'foundation-roadmap.md')}</p>` : ''}</div></li>`
        })
        .join('')
      const label = { done: 'Done', now: 'We are here', todo: 'To come' }[state]
      return `<article class="stage ${state} reveal" id="stage-${letter.toLowerCase()}"><header><span class="letter">${letter}</span><div><h3>${escape(name)}</h3>${/^[*\d]/.test(opening) ? '' : `<p>${inline(opening, 'foundation-roadmap.md')}</p>`}</div><span class="count"><b>${made}</b> / ${mine.length}<small>${label}</small></span></header><ol class="steps">${lines}</ol></article>`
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
        const mark = out ? `<small>Released in ${out}</small>` : built ? '<small class="up">Built, in the next release</small>' : '<small class="up">To come</small>'
        return { open: !out, html: `<li class="${out ? 'done' : built ? 'up' : ''}"><b>${id}</b><div><h4>${inline(title)} ${mark}</h4>${out ? '' : `<p>${inline(first(words), 'roadmap.md')}</p>`}</div></li>` }
      })
      const open = lines.filter((line) => line.open).length
      const count = lines.length ? `<span class="count"><b>${lines.length - open}</b> / ${lines.length}<small>${open ? 'Open' : 'Released'}</small></span>` : `<span class="count"><b>${done}</b> / ${all.length}<small>The foundation</small></span>`
      const body = lines.length ? `<ol class="steps">${lines.map((line) => line.html).join('')}</ol>` : `<ol class="steps"><li class="up"><b>${number}</b><div><h4>Its steps are the foundation, stage by stage, <a href="#stage-a">above</a>.</h4></div></li></ol>`
      return `<article class="stage ${lines.length && !open ? 'done' : 'now'} reveal"><header><span class="letter">${number}</span><div><h3>${inline(name)}</h3></div>${count}</header>${body}</article>`
    })
    .join('')
  const later = [...(road.split(/^## Not now\n/m)[1] ?? '').split(/^## /m)[0].matchAll(/^- (.*)$/gm)].map(([, words]) => `<li>${inline(words, 'roadmap.md')}</li>`).join('')

  const share = Math.round((done / all.length) * 100)
  return {
    path: 'roadmap/',
    crumb: 'Roadmap',
    title: 'Skelpy roadmap: what is built and what comes next',
    description: `The whole plan of Skelpy, stage by stage: ${done} of ${all.length} steps of the foundation are done. See what each step adds, when it was finished, and what comes next.`,
    body: `<section class="hero small">
  <div class="sky" aria-hidden="true"><i></i><i></i><i></i></div>
  <h1 class="reveal"><span class="eyebrow">The roadmap of Skelpy</span>${done} of ${all.length} steps. <span class="grad">All in the open.</span></h1>
  <p class="lead reveal" style="--i:1">A language is built in an order, and here is ours: every step, what it adds, the day it was done, and what comes after. This page is made from <a href="${DOCS}/foundation-roadmap.md">the roadmap in the repository</a> each time the site is built, so it is never behind the work.</p>
  <div class="meter reveal" style="--i:2" role="img" aria-label="${done} of ${all.length} steps done, ${share} percent"><i style="--to:${share}%"></i></div>
  <p class="lead reveal" style="--i:3">${next ? `<b>Next up: ${next.id}, ${inline(next.name)}.</b>` : '<b>The foundation is built.</b>'}</p>
</section>
<section class="prose">
  <div class="reveal"><span class="eyebrow">The foundation</span><h2>Ten stages, from the ground to machine code.</h2><p class="lead">Skelpy in Rust, on a runtime of its own, for any client. A step is done when its tests hold on Linux and Windows, and not before.</p></div>
  <div class="stages">${stages}</div>
</section>
<section class="prose">
  <div class="reveal"><span class="eyebrow">Before the foundation</span><h2>The phases that brought Skelpy here.</h2><p class="lead">The first roadmap, phase by phase. What a release holds is closed, and what is still open says where it stands.</p></div>
  <div class="stages">${phases}</div>
  ${later ? `<div class="reveal stack" style="margin-top:2.5rem"><h3>Not now</h3><ul class="ticks plain">${later}</ul></div>` : ''}
</section>
<section class="cta">
  <div class="glow" aria-hidden="true"></div>
  <h2 class="reveal">Built in the open. <span class="grad">Come and build.</span></h2>
  <div class="acts reveal" style="--i:1"><a class="btn" href="${BASE}install/">Install Skelpy →</a><a class="btn ghost" href="${REPO}">The code on GitHub</a></div>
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
