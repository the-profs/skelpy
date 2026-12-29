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

const built = [...steps.values()].filter((step) => step.done).length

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
    const bar = title ? `<figcaption>${escape(title)}</figcaption>` : ''
    return `<figure class="code${extra ? ' ' + extra : ''}">${bar}<pre><code class="lang-${lang}">${colour(code, lang)}</code></pre></figure>`
  })
}

// The comparisons of each piece and the measures the changelog gives are written once, in compare.json.
const compare = JSON.parse(readFileSync(join(here, 'compare.json'), 'utf8'))
const cell = { yes: ['yes', 'Yes'], add: ['add', 'Add-on'], no: ['no', 'No'] }

// A piece beside three others, row by row, as a register: what is in the box is said in words, and Skelpy's column is
// the one set heavier.
function matrix(piece) {
  const { with: others, rows } = compare.pieces[piece]
  const head = ['Skelpy', ...others].map((name, at) => `<th scope="col"${at ? '' : ' class="me"'}>${escape(name)}</th>`).join('')
  const body = rows
    .map(([what, ...cells]) => `<tr><th scope="row">${escape(what)}</th>${cells.map((value, at) => `<td class="${cell[value]?.[0] ?? 'add'}${at ? '' : ' me'}">${escape(cell[value]?.[1] ?? value)}</td>`).join('')}</tr>`)
    .join('')
  return `<div class="scroll"><table class="register compare"><thead><tr><td></td>${head}</tr></thead><tbody>${body}</tbody></table></div><p class="note">${escape(compare.legend)}</p>`
}

// How fast a piece runs beside the others has not been measured, and the page says so in words: what will be measured,
// against whom, and that no number is drawn until one exists.
const pieceNames = { language: 'The language', frontend: 'The front end', backend: 'The back end', database: 'The database' }
const list = (names) => `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`
function race(piece) {
  return `<p class="note">Speed beside them is not measured yet. <a href="${BASE}performance/">What will be measured</a></p>`
}
function races() {
  const entries = Object.entries(compare.pieces)
  const keys = entries.map(([piece]) => `<button class="btn" type="button" data-key="${piece}">${pieceNames[piece]}</button>`).join('')
  const said = entries.map(([piece, { with: others, race: measures }], at) => `<div class="picked" data-for="${piece}"${at ? ' hidden' : ''}><p class="result"><b>Not run yet.</b>Beside ${escape(list(others))}, on one machine, under one load:</p><ul class="plain">${measures.map((what) => `<li>${escape(what)}</li>`).join('')}</ul></div>`).join('')
  return `<div data-pick><p class="tray">${keys}</p>${said}</div>`
}

const time = (micros) => (micros >= 1000 ? `${+(micros / 1000).toPrecision(3)} ms` : `${micros} µs`)

// What Skelpy measured of itself, before a change and after it, as the changelog says it: each a dimension string
// between its two real ends, the time before and the time now, with how many times faster set on it.
function measured(most) {
  const rows = (Array.isArray(most) ? most.map((at) => compare.measured[at]) : compare.measured.slice(0, most))
    .map(({ what, before, now, under }) => `<li><p class="what">${escape(what)}</p><p class="span"><span class="num">${time(before)} before</span><b>${under ? 'Over ' : ''}${Math.round(before / now).toLocaleString('en')} times faster</b><span class="num">${under ? 'under ' : ''}${time(now)} now</span></p></li>`)
    .join('')
  return `<figure class="measures"><ol class="spans">${rows}</ol></figure>`
}

// The stages of the foundation, in their order, each with the steps it has and how many are built.
const stages = [...foundation.matchAll(/^## Stage ([A-J])\. (.+)$/gm)].map(([, letter, name]) => {
  const mine = [...steps.values()].filter((step) => step.id.startsWith(letter))
  return { letter, name, mine, made: mine.filter((step) => step.done).length }
})

// The stages along one line, a tick at each: the stage, its name, and how many of its steps are built.
function run() {
  return `<ol class="run">${stages.map(({ letter, name, mine, made }) => `<li${made === mine.length ? ' class="built"' : ''}><a href="${BASE}roadmap/#stage-${letter.toLowerCase()}"><b class="num">${letter}</b><span>${escape(name)}</span><small class="num">${made} of ${mine.length}</small></a></li>`).join('')}</ol>`
}

// Named steps of the roadmap as a register, each with where it stands, as the roadmap says it.
function register(ids) {
  const next = [...steps.values()].find((step) => !step.done)
  const rows = ids.map((id) => steps.get(id)).map((step) => `<tr><td class="num">${step.id}</td><th scope="row">${inline(step.name)}</th><td>${step.done ? `Built${step.day ? `, ${step.day}` : ''}` : step === next ? 'Next up' : 'To come'}</td></tr>`).join('')
  return `<div class="scroll"><table class="register"><thead><tr><th>Step</th><th>What it adds</th><th>State</th></tr></thead><tbody>${rows}</tbody></table></div>`
}

function fill(html) {
  return html
    .replace(/\{\{compare:(\w+)\}\}/g, (_, piece) => matrix(piece))
    .replace(/\{\{race:(\w+)\}\}/g, (_, piece) => race(piece))
    .replace(/\{\{races\}\}/g, races)
    .replace(/\{\{measured(?::(#?[\d,]+))?\}\}/g, (_, most) => measured(most?.startsWith('#') ? most.slice(1).split(',').map(Number) : most ? Number(most) : undefined))
    .replace(/\{\{coming:(\w+)\}\}/g, (_, piece) => {
      if (!(piece in pieces)) throw new Error(`no piece is named ${piece}`)
      return pieces[piece].every((id) => steps.get(id).done) ? '' : '<span class="tag">Coming</span>'
    })
    .replace(/\{\{run\}\}/g, run)
    .replace(/\{\{steps:([A-J0-9,]+)\}\}/g, (_, ids) => register(ids.split(',')))
    .replaceAll('{{done}}', String(built))
    .replaceAll('{{total}}', String(steps.size))
    .replaceAll('{{base}}', BASE)
    .replaceAll('{{repo}}', REPO)
    .replaceAll('{{docs}}', DOCS)
    .replaceAll('{{version}}', version)
}

const text = (html) => html.replace(/<[^>]+>/g, '').replace(/\s+/g, ' ').trim()

// The words a reader reads are set with the quotes of print; what is code, or inside a tag, is left as it was typed.
function typeset(html) {
  let code = 0
  return html.replace(/<[^>]+>|[^<]+/g, (part) => {
    if (part[0] === '<') {
      if (/^<(code|pre|script|style)\b/.test(part)) code++
      else if (/^<\/(code|pre|script|style)>/.test(part)) code--
      return part
    }
    return code ? part : part.replace(/(\w)'(\w)/g, '$1’$2').replace(/"([^"]*)"/g, '“$1”')
  })
}

function page(file) {
  const source = readFileSync(join(here, 'pages', file), 'utf8')
  const end = source.indexOf('-->')
  const meta = JSON.parse(source.slice(4, end))
  return { ...meta, body: typeset(blocks(fill(source.slice(end + 3)))) }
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
  const asked = [...one.body.matchAll(/<div class="qa"><h2>([\s\S]*?)<\/h2>([\s\S]*?)<\/div>/g)]
  if (asked.length) {
    graph.push({
      '@type': 'FAQPage',
      mainEntity: asked.map(([, question, answer]) => ({ '@type': 'Question', name: text(question), acceptedAnswer: { '@type': 'Answer', text: text(answer) } })),
    })
  }
  return JSON.stringify({ '@context': 'https://schema.org', '@graph': graph }).replace(/</g, '\\u003c')
}

const logo = `<b class="word">Skelpy</b>`

function frame(one) {
  const url = ORIGIN + BASE + one.path
  const link = ([path, name]) => `<a href="${BASE}${path}"${path === one.path ? ' aria-current="page"' : ''}>${name}</a>`
  const links = nav.map(link).join('')
  // The bar at the top names the pieces and the roadmap; the rest is a line down, in the foot of every page.
  const top = nav.filter(([path]) => ['language/', 'frontend/', 'backend/', 'database/', 'native/', 'roadmap/'].includes(path)).map(link).join('')
  return `<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${escape(one.title)}</title>
<meta name="description" content="${escape(one.description)}">
${one.hidden ? '<meta name="robots" content="noindex">' : `<link rel="canonical" href="${url}">`}
<meta name="theme-color" content="#0d3970">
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
<body>
<a class="skip" href="#main">Skip to the page</a>
<header class="top">
<a class="brand" href="${BASE}" aria-label="Skelpy, home">${logo}</a>
<nav aria-label="The pieces of Skelpy">${top}</nav>
<span class="side"><a class="gh" href="${REPO}" rel="noopener">GitHub</a><a class="btn primary small" href="${BASE}install/">Install</a></span>
</header>
<main id="main">${one.body}</main>
<footer class="foot">
<div class="cols">
<div><a class="brand" href="${BASE}">${logo}</a></div>
<div><h2>Pieces</h2>${links}</div>
<div><h2>Learn</h2><a href="${BASE}install/">Install</a><a href="${DOCS}/guide.md">Guide</a><a href="${DOCS}/reference.md">Reference</a><a href="${DOCS}/errors.md">Every mistake, fixed</a><a href="${DOCS}/spec/grammar.md">Grammar</a></div>
<div><h2>Project</h2><a href="${REPO}">GitHub</a><a href="${REPO}/releases/latest">Release ${version}</a><a href="${REPO}/blob/main/CHANGELOG.md">Changelog</a><a href="${BASE}roadmap/">Roadmap</a><a href="${REPO}/blob/main/CONTRIBUTING.md">Contribute</a></div>
</div>
<dl class="block"><div><dt>Project</dt><dd>Skelpy</dd></div><div><dt>Sheet</dt><dd>${escape(one.crumb ?? 'Home')}</dd></div><div><dt>Release</dt><dd class="num">${version}</dd></div><div><dt>Built</dt><dd class="num">${built} of ${steps.size} steps</dd></div><div><dt>Licence</dt><dd>MIT</dd></div></dl>
<p class="fine"><span class="tag">Coming</span> marks a <a href="${BASE}roadmap/">roadmap</a> step not built yet.</p>
</footer>
</body>
</html>
`
}

rmSync(out, { recursive: true, force: true })
mkdirSync(out, { recursive: true })
cpSync(join(here, 'assets'), join(out, 'assets'), { recursive: true })
// The stylesheet is written in parts, the faces, the tokens of the theme, the base, and the site, and served as one file.
{
  const css = (name) => readFileSync(join(here, 'assets', name), 'utf8')
  writeFileSync(join(out, 'assets', 'site.css'), css('site.css').replace(/^@import url\("\.\/([\w.-]+)"\);$/gm, (_, name) => css(name).trim()))
  for (const part of ['fonts.css', 'tokens.css', 'base.css']) rmSync(join(out, 'assets', part))
}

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

// The page of the roadmap: the foundation stage by stage, then the phases that came before it, each a register.
function roadmap() {
  const all = [...steps.values()]
  const next = all.find((step) => !step.done)
  const sheets = foundation
    .split(/^## /m)
    .filter((part) => part.startsWith('Stage '))
    .map((part) => {
      const [, letter, name] = /^Stage ([A-J])\. (.+)/.exec(part)
      const told = new Map([...part.matchAll(/^\*\*([A-J]\d+)\. .+?\.\*\* (.*)$/gm)].map(([, id, words]) => [id, words.split(' *Done when:*')[0]]))
      const { mine, made } = stages.find((stage) => stage.letter === letter)
      const rows = mine
        .map((step) => `<tr><td class="num">${step.id}</td><th scope="row">${inline(step.name)}${!step.done && told.get(step.id) ? `<p>${inline(first(told.get(step.id)), 'foundation-roadmap.md')}</p>` : ''}</th><td>${step.done ? `Built${step.day ? `, ${step.day}` : ''}` : step === next ? 'Next up' : 'To come'}</td></tr>`)
        .join('')
      return `<article class="sheet" id="stage-${letter.toLowerCase()}"><h3><span class="num">${letter}</span> ${escape(name)} <small class="num">${made} of ${mine.length}</small></h3><div class="scroll"><table class="register"><tbody>${rows}</tbody></table></div></article>`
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
        return { out, html: `<tr><td class="num">${id}</td><th scope="row">${inline(title)}</th><td>${out ? `Released in ${out}` : /^Built on/.test(words) ? 'Built, in the next release' : 'To come'}</td></tr>` }
      })
      const count = lines.length ? `${lines.filter((line) => line.out).length} of ${lines.length}` : `${built} of ${all.length}`
      const body = lines.length ? lines.map((line) => line.html).join('') : `<tr><td class="num">${number}</td><th scope="row">Its steps are the foundation, stage by stage, <a href="#stage-a">above</a>.</th><td>In work</td></tr>`
      return `<article class="sheet"><h3><span class="num">${number}</span> ${inline(name)} <small class="num">${count}</small></h3><div class="scroll"><table class="register"><tbody>${body}</tbody></table></div></article>`
    })
    .join('')
  const later = [...(road.split(/^## Not now\n/m)[1] ?? '').split(/^## /m)[0].matchAll(/^- (.*)$/gm)].map(([, words]) => `<li>${inline(words, 'roadmap.md')}</li>`).join('')

  return {
    path: 'roadmap/',
    crumb: 'Roadmap',
    title: 'Skelpy roadmap: what is built and what comes next',
    description: `The whole plan of Skelpy, stage by stage: ${built} of ${all.length} steps of the foundation are built. See what each step adds, when it was finished, and what comes next.`,
    body: typeset(`<section class="band first">
  <div class="container">
    <div class="head"><h1>${built} of ${all.length} steps built.</h1><p class="lead">${next ? `Next up: ${next.id}, ${inline(next.name)}.` : 'The foundation is built.'}</p></div>
    ${run()}
  </div>
</section>
<section class="band dark">
  <div class="container">
    <div class="head"><h2>Ten stages, ground to machine code.</h2><p class="lead">A step is built when its tests hold on Linux and Windows. This page is made from <a href="${DOCS}/foundation-roadmap.md">the roadmap in the repository</a> at every build.</p></div>
    <div class="sheets">${sheets}</div>
  </div>
</section>
<section class="band">
  <div class="container">
    <div class="head"><h2>The phases before the foundation.</h2><p class="lead">The first roadmap. What a release holds is closed.</p></div>
    <div class="sheets">${phases}</div>
    ${later ? `<h3 class="later">Not now</h3><ul class="plain">${later}</ul>` : ''}
  </div>
</section>
<section class="band last">
  <div class="container">
    <h2>Built in the open.</h2>
    <p class="acts"><a class="btn primary" href="${BASE}install/">Install Skelpy</a><a class="btn" href="${REPO}">The code on GitHub</a></p>
  </div>
</section>`),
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
