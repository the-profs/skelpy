// What a compiled screen is drawn with, and the window that holds it on a page (docs/design/compiled.md, "What a
// compiled screen is"). The module of a screen (crates/skelpy-front/src/screen.rs) says what the screen draws; this
// says, once for every screen, how: a template copied, the rows of a list kept by their keys, a side of a condition
// made and let go, an event heard once for the page, the calls on their way. It knows nothing of where the values
// come from: a host gives them (`show`, `take`) and is asked what a window cannot do alone (`call`, `go`, `back`,
// `set`). The page of an application is such a host, and so is the connection to a Skelpy server.
import { Engine, bail, begin, cost, shown, there } from './values.js'
import { FORGOTTEN, Id, SEALED, Some, Tag, Tuple } from './kinds.js'

// A template read from its HTML, which the compiler writes only for nodes a browser reads as written. One node at
// its top is the template, and several are a fragment.
export const T = (html) => {
  const holder = document.createElement('template')
  holder.innerHTML = html
  return one(holder.content)
}
const one = (content) => (content.childNodes.length === 1 ? content.firstChild : content)

const SVG = 'http://www.w3.org/2000/svg'
const build = (nodes, svg, into) => {
  for (const node of nodes) {
    if (node === 0) into.append(document.createComment(''))
    else if (typeof node === 'string') into.append(document.createTextNode(node))
    else {
      // The elements inside an `<svg>` are of SVG, but inside its `<foreignObject>`.
      const [tag, attrs, ...inside] = node
      const drawn = svg || tag === 'svg'
      const el = drawn ? document.createElementNS(SVG, tag) : document.createElement(tag)
      for (let at = 0; at < attrs.length; at += 2) el.setAttribute(attrs[at], attrs[at + 1])
      build(inside, drawn && tag !== 'foreignObject', el)
      into.append(el)
    }
  }
}
// A template built node by node: a text is a text, 0 a place held, and an element its tag, its attributes as names
// and values one after the other, then its nodes. Any nodes are built so, also those HTML has rules for.
export const Y = (nodes, svg) => {
  const content = document.createDocumentFragment()
  build(nodes, !!svg, content)
  return one(content)
}

// A value as a page shows it in a text or an attribute (crates/skelpy-core/src/value/mod.rs, `write_shown`): what
// was forgotten, and what is another person's, as nothing, and the others as a program shows them. Of the kinds the
// compiler takes in a hole, none of which may be missing; any other is the evaluator's. `show` is how a value of the
// kind of the hole is shown, when it is none of those `shown` shows.
export const S = (v, show = shown) => (v === SEALED || v === FORGOTTEN ? '' : show(v))

// What an attribute given a value holds, or null when it is not there: a Bool sets it or takes it away, and an
// attribute of ARIA says `true` or `false`.
export const G = (v, aria, show) => (v === true ? (aria ? 'true' : '') : v === false ? (aria ? 'false' : null) : S(v, show))

// The spaces a text of Rust is trimmed of, which are not those JavaScript trims.
const SPACES = '[\\t-\\r \\u0085\\u00a0\\u1680\\u2000-\\u200a\\u2028\\u2029\\u202f\\u205f\\u3000]*'
const SCHEME = new RegExp(`^${SPACES}[A-Za-z][A-Za-z0-9+.-]*:`)
const WEB = new RegExp(`^${SPACES}(?:https?|mailto):`, 'i')
// An address: one whose scheme is not of the web or a mail is not set, so a value of the data is never code.
export const U = (text) => (text !== null && SCHEME.test(text) && !WEB.test(text) ? null : text)

// An attribute set, or taken away.
export const A = (el, name, value) => {
  if (value === null) el.removeAttribute(name)
  else el.setAttribute(name, value)
}

// What a control bound to a value shows: what a person typed as they typed it, while that is still the value, and
// the value once the program made it another, even with the focus. The control is told only a value that is not
// the one it was told, or was found to hold, last.
export const C = (el, text) => {
  if (el.$given !== text) {
    el.$given = text
    if (el.value !== text) el.value = text
  }
}

// The key a row is kept by.
export const K = (v) => {
  switch (typeof v) {
    case 'string':
    case 'number':
    case 'boolean':
      return v
    case 'bigint':
      return String(v)
  }
  if (v instanceof Id) return v.hex
  if (v instanceof Tag) return v.name
  if (v instanceof Tuple) return v.values.map(K).join('\u0001')
  return bail('a key of this kind')
}

// What gives the engine what the screen of a window asks it (`more`, in the module of the screen), once it came: the
// screen is then drawn again, with what it waited for. One that does not come is asked for again the next time. What
// this gives does again what a person did on an element that waits for the engine, where the element is still there
// once the engine is, or says that it could not be done.
const coming = (w) => {
  const of = w.of
  w.comes ||= of
    .more()
    .then((reserve) => reserve.load(reserve.given))
    .then(
      (ask) => {
        if (w.of !== of) return
        w.ask = ask
        w.d(-1)
      },
      (stop) => {
        if (w.of === of) w.comes = null
        console.error(stop)
      },
    )
  const { comes } = w
  return (el, again) => comes.then(() => el.isConnected && (w.ask ? again() : w.say(w.sentence('unavailable'))))
}
// An expression of a screen that may stop as the page works it out, `work`, in so many steps, or that the page does
// not compute at all, `work` being 0: the engine is asked it then, by its place among those the screen gives the
// engine, with the values of the names bound around it. Until the engine is there the part keeps what it showed.
export const V = (w, work, steps, at, ...bound) => {
  w.binds = null
  if (work) {
    try {
      cost(steps)
      return work()
    } catch (stop) {
      if (!(stop instanceof Engine) || stop.halts) throw stop
    }
  }
  for (const held of bound) there(held)
  const { ask } = w
  if (!ask) return bail('the engine, which is on its way', coming(w))
  const value = ask(w, at, ...bound)
  w.binds = ask.b
  return value === undefined ? bail(ask.s, true) : value
}
// A condition that binds what it finds, which is given to `binds` when it is the engine that found it.
export const W = (w, binds, ...of) => {
  const holds = V(w, ...of)
  if (w.binds) binds(w.binds)
  return holds
}

const NONE = Object.freeze([])
// The rows of a flow that the window holds by a name: none before they come.
export const R = (rows, name) => rows[name] || NONE

// A heading or a title of the page was made, let go, or written: the page is named again after the paint.
let renamed = false
export const named = () => {
  renamed = true
}

// A block that never changes: the copy of a template, which is one element.
const nothing = () => {}
export const still = (template) => () => {
  const r = template.cloneNode(true)
  return { a: r, b: r, p: nothing }
}

// The nodes of a block, from its first to its last, laid before a node of an element.
const lay = (into, block, before) => {
  let node = block.a
  if (node === block.b) return into.insertBefore(node, before)
  for (;;) {
    const next = node.nextSibling
    into.insertBefore(node, before)
    if (node === block.b) return
    node = next
  }
}
// A block comes to the page. One that holds a heading or a title may name the page, whether a part of it writes
// the heading or not, as one that goes does and one that is put elsewhere.
const put = (into, block, before) => {
  if (block.n) renamed = true
  lay(into, block, before)
}
// A block that is on the page is put elsewhere: moved where a browser can move it, it keeps its state, the focus, a
// frame, a transition.
const move = (into, block, before) => {
  if (block.n) renamed = true
  if (!into.moveBefore) return lay(into, block, before)
  let node = block.a
  for (;;) {
    const next = node.nextSibling
    into.moveBefore(node, before)
    if (node === block.b) return
    node = next
  }
}
const drop = (block) => {
  if (block.n) renamed = true
  let node = block.a
  for (;;) {
    const next = node.nextSibling
    node.remove()
    if (node === block.b) return
    node = next
  }
}

// An `s-if`: the side that is drawn, made when the condition turns to it and let go when it turns away. A condition
// that did not answer leaves what is there.
export const when = (parent, before, then, other) => {
  let on = null
  let block = null
  return (cond, d) => {
    if (cond === on) return block && block.p(d)
    if (cond !== true && cond !== false) return
    if (block) drop(block)
    on = cond
    const make = cond ? then : other
    block = make ? make() : null
    if (block) put(parent || before.parentNode, block, before)
  }
}

// The longest run of rows that stay in the order they were in: by the places they had, the places in `had` of one
// longest run that rises.
const longest = (had) => {
  const ends = []
  const before = new Array(had.length)
  for (let at = 0; at < had.length; at++) {
    if (had[at] < 0) continue
    let low = 0
    let high = ends.length
    while (low < high) {
      const mid = (low + high) >> 1
      if (had[ends[mid]] < had[at]) low = mid + 1
      else high = mid
    }
    before[at] = low > 0 ? ends[low - 1] : -1
    ends[low] = at
  }
  const stay = new Set()
  for (let at = ends.length > 0 ? ends[ends.length - 1] : -1; at >= 0; at = before[at]) stay.add(at)
  return stay
}

// What a list holds from `at` to `to` is `mid` from then on.
const mend = (all, at, to, mid) => all.slice(0, at).concat(mid, all.slice(to))

// An `s-for`: each row a block, kept by its key while the list holds a row of that key. The rows at the start of a
// list that are the rows they were stand where they stood, and with keys those at its end do: none of them is read,
// and a key is worked out of the rows between them alone, so a row that changes, comes, or goes costs what it is and
// not what the list is. A row that is the row it was is drawn again only when something it reads changed (`inside`),
// one whose value is another is drawn with it, one that is new is made, and only the rows out of their order are
// moved. Two rows of one key are two rows. Without keys a row is its place.
export const each = (parent, before, make, key, inside) => {
  let blocks = []
  let keyed = []
  let rows = []
  return (list, d) => {
    if (!Array.isArray(list)) return
    if (list === rows) {
      if (d & inside) for (const block of blocks) block.p(d, block.v)
      return
    }
    const count = list.length
    const old = blocks.length
    const both = Math.min(count, old)
    let head = 0
    while (head < both && list[head] === rows[head]) head++
    let tail = 0
    if (key) while (tail < both - head && list[count - 1 - tail] === rows[old - 1 - tail]) tail++
    const from = old - tail
    const size = count - tail - head
    // The keys first, so a key that stops leaves the rows as they are.
    const next = new Array(size)
    for (let at = 0; at < size; at++) next[at] = key ? key(list[head + at]) : head + at
    // Where the rows of each key were, of those that do not stand, in their order: two rows of one key are two rows.
    const held = new Map()
    for (let at = head; at < from; at++) {
      const stood = held.get(keyed[at])
      if (stood) stood.push(at)
      else held.set(keyed[at], [at])
    }
    if (d & inside) for (let at = 0; at < old; at++) if (at < head || at >= from) blocks[at].p(d, blocks[at].v)
    const drawn = new Array(size)
    const had = new Array(size)
    let moved = false
    let last = -1
    for (let at = 0; at < size; at++) {
      const row = list[head + at]
      const was = held.get(next[at])?.shift()
      if (was === undefined) {
        const block = make(row)
        block.v = row
        drawn[at] = block
        had[at] = -1
        moved = true
      } else {
        const block = blocks[was]
        if (block.v !== row) block.p(d | 1, (block.v = row))
        else if (d & inside) block.p(d, row)
        drawn[at] = block
        had[at] = was
        if (was < last) moved = true
        last = was
      }
    }
    for (const stood of held.values()) for (const at of stood) drop(blocks[at])
    if (moved) {
      const into = parent || before.parentNode
      const stay = longest(had)
      // The rows that stand at the end are after every other.
      let after = tail > 0 ? blocks[from].a : before
      for (let at = size - 1; at >= 0; at--) {
        const block = drawn[at]
        if (had[at] < 0) put(into, block, after)
        else if (!stay.has(at)) move(into, block, after)
        after = block.a
      }
    }
    blocks = mend(blocks, head, from, drawn)
    keyed = mend(keyed, head, from, next)
    rows = list
  }
}

// Whether two values a window keeps are one: what is no record or list by its value, and those by being the same.
const same = (a, b) => a === b || (a instanceof Id && b instanceof Id && a.hex === b.hex)
// Whether a list of values begins with these.
const begins = (args, first) => first.every((value, at) => at < args.length && same(args[at], value))
// How many of the first values of two lists are the same.
const alike = (a, b) => {
  let at = 0
  while (at < a.length && at < b.length && same(a[at], b[at])) at++
  return at
}
// The most calls a window remembers what was said of.
const SAID = 1000

// A window: a screen drawn in an element of a page and kept as its values say. `host` is asked what the window
// cannot do alone: `call(name, args, field)`, which answers once the call is done with nothing, or with
// `{ refused }`, the text or the value the call was refused with, or `{ failed }`, the word it failed with, and is
// given the input a call made as a person types is typed into; `go(name, args, within)`; `back()`;
// `set(name, value)`, a value the window keeps that a person changed, which answers `false` of one the window is
// not to hold; `waits(name)`, whether what a person sent by an effect is still on its way after its calls were
// answered, which `wake` says changed; `say(text)`, what the window says over its page when the page has no element
// for it (`says`); and `sentence(word)`, the sentence of a word a call fails with, in the language of the page.
export const open = (app, host = {}, says = null) => {
  // The values the screen reads by a name, and the rows of each flow. They are the same two objects for as long as
  // the window is, and the values in them are never changed where they are: a value that changes is another value.
  const e = Object.create(null)
  const r = Object.create(null)
  let block = null
  let bits = new Map()
  let dirty = 0
  let doing = 0
  // The names of the values the window keeps itself: what its screen was opened with, and its locals.
  let kept = new Set()
  // Whether one of its locals waits for what it starts from.
  let late = false
  // A form is put back to what it starts with: each value is told again, also one that is what it was.
  let again = false
  // The calls on their way, and what was said of the last calls: which was refused, and why.
  const pending = []
  let said = []
  const title = document.title

  const bit = (what) => bits.get(what) || 0
  const say = (text) => {
    if (!says) return host.say && host.say(text)
    says.textContent = ''
    if (!text) return
    const over = [...document.querySelectorAll('dialog:modal')].pop() || document.body
    if (says.parentNode !== over) over.append(says)
    says.textContent = text
  }
  if (says) says.addEventListener('click', () => say(''))

  // The page is named as its view says, by a `<title>`, or else by its first heading, so a tab, a bookmark and a
  // screen reader tell a screen from another.
  const entitle = () => {
    renamed = false
    const naming = [...app.getElementsByTagName('title')].find((el) => el instanceof HTMLTitleElement)
    const text = (naming || app.querySelector('h1'))?.textContent.trim().replace(/\s+/g, ' ') || title
    if (document.title !== text) document.title = text
  }

  // A window that came to another place puts the focus at its start, as a page that loads does: on its first
  // heading, or on the screen. A dialog that opened with it keeps the focus it took.
  const arrive = () => {
    if (document.activeElement?.closest('dialog[open]')) return
    const at = app.querySelector('h1') || app.querySelector('h2, main') || app
    if (!at.matches('a[href], button, input, select, textarea, [tabindex]')) at.setAttribute('tabindex', '-1')
    at.focus({ preventScroll: true })
    window.scrollTo(0, 0)
  }

  // A value the window keeps starts as its screen says, from what the window holds by then, those before it too:
  // unless it was given, as by a server, where it started. One whose start stops is not there, and one that starts
  // from what is not there yet starts once it is.
  const fill = () => {
    const { starts } = w.of
    late = false
    for (const name in starts) {
      if (name in e) continue
      try {
        e[name] = starts[name](e, w)
        dirty |= bit(`=${name}`)
      } catch (stop) {
        w.x(stop)
        late ||= !!stop.halts
      }
    }
  }
  const paint = () => {
    while (dirty !== 0 && block) {
      begin()
      if (late) fill()
      const d = dirty
      dirty = 0
      block.p(d)
    }
    if (renamed) entitle()
  }
  // What the page does at one time, an event, what a host gives, an answer, is drawn once, when it is done.
  const once = (work) => {
    doing++
    try {
      return work()
    } finally {
      if (--doing === 0) paint()
    }
  }

  // What was said before of the same call goes, and so does a call that was made and that this one hides
  // (crates/skelpy-client/src/calls.rs, `say`).
  const note = (name, args, why) => {
    said = said.filter(([of, given]) => of !== name || given.length !== args.length || alike(given, args) !== args.length)
    const refused = []
    said = said.filter(([of, given, was]) => {
      if (of === name && was !== undefined) refused.push(given)
      return of !== name || was !== undefined || refused.some((one) => alike(given, one) > alike(args, one))
    })
    if (said.length === SAID) said.shift()
    said.push([name, args, why])
  }
  // A call was refused: the page says why when it reads why a call of this effect was, and the window says it over
  // the page when it does not (crates/skelpy-client/src/session.rs, `refused`).
  const refused = (call, why) => {
    if (bits.has(`!${call.name}`) && typeof why === 'string') {
      note(call.name, call.args, why)
      dirty |= bit(`!${call.name}`)
    } else say(typeof why === 'string' ? why : sentence('unavailable'))
  }
  const sentence = (word) => (host.sentence && host.sentence(word)) || word
  // A form whose call committed, or that a person reset: each input goes back to what it starts with, and is told
  // again what it holds.
  const reset = (form) => {
    for (const input of form.querySelectorAll('input, textarea, select')) input.$given = undefined
    does(form, '$form', true)
  }
  // What an element does, as an event or as a form that is cleared: once the engine is there, where it waits for it.
  const does = (el, what, clears) => {
    again = !!clears
    try {
      begin()
      el[what]()
    } catch (stop) {
      w.x(stop)
      if (stop.halts?.call) stop.halts(el, () => does(el, what, clears))
    } finally {
      again = false
    }
  }
  const answered = (call, answer) => {
    const at = pending.indexOf(call)
    if (at < 0) return
    pending.splice(at, 1)
    dirty |= bit(`?${call.name}`)
    if (call.form) call.form.$out = false
    if (answer && 'refused' in answer) refused(call, answer.refused)
    else if (answer && 'failed' in answer) refused(call, sentence(answer.failed))
    else if (call.form && call.form.isConnected) reset(call.form)
  }

  const w = {
    e,
    r,
    // A part stopped: what JavaScript does not compute is the evaluator's, and the part keeps what it showed. Any
    // other stop is a mistake of the page, and is one.
    x(stop) {
      if (!(stop instanceof Engine)) throw stop
    },
    // Whether a call of an effect that was given these first is on its way, or, of any call of it, whether the
    // host says that one is.
    q: (name, first) =>
      pending.some((call) => call.name === name && begins(call.args, first)) ||
      (first.length === 0 && !!host.waits && host.waits(name)),
    // Why the last call of an effect that was given these first was refused: an `Option` of it.
    f(name, first) {
      for (let at = said.length - 1; at >= 0; at--) {
        const [of, args, why] = said[at]
        if (of === name && begins(args, first)) return why === undefined ? null : new Some(why)
      }
      return null
    },
    // A value the window keeps is given another value, which the host is told.
    s(name, value) {
      if (same(e[name], value) && !again) return
      if (host.set && host.set(name, value) === false) return
      e[name] = value
      dirty |= bit(`=${name}`)
      if (doing === 0) paint()
    },
    // Own values changed, by their bits.
    d(mask) {
      dirty |= mask
      if (doing === 0) paint()
    },
    // A call of an effect. One made inside an element with `s-form` is made once at a time, and clears the inputs
    // of the form when it commits. One made as a person types lets go of the one made before it from the same input.
    c(name, args, node, typed) {
      let form = null
      for (let at = node; at && at !== app; at = at.parentNode) {
        if (at.$form) {
          form = at
          break
        }
      }
      if (form && form.$out) return
      // A call is made, which clears why the one before it was refused, and what the window said.
      note(name, args, undefined)
      say('')
      if (typed) {
        const older = pending.findIndex((call) => call.field === node)
        if (older >= 0) pending.splice(older, 1)
      }
      const call = { name, args, form, field: typed ? node : null }
      if (form) form.$out = true
      pending.push(call)
      dirty |= bit(`?${name}`) | bit(`!${name}`)
      const done = (answer) => once(() => answered(call, answer))
      Promise.resolve()
        .then(() => (host.call ? host.call(name, args, call.field) : { failed: 'unavailable' }))
        .then(done, () => done({ failed: 'unavailable' }))
      if (doing === 0) paint()
    },
    g(name, args, within) {
      say('')
      if (host.go) host.go(name, args, within)
    },
    b() {
      say('')
      if (host.back) host.back()
    },
    // What the host answers of these effects, `waits`, is no more what it was.
    wake(names) {
      for (const name of names) dirty |= bit(`?${name}`)
      if (doing === 0) paint()
    },
    // The window says a text over its page, or nothing more, and what it says of its own.
    say,
    sentence,

    // A screen is drawn in place of the one before: the module of the screen, what it is opened with, and what it
    // shows, by name. At another place the values of the window start again. `arrived` says that the person came here
    // from another screen, which puts the focus at the start of this one, and what the window said of the one before
    // is said no more. A call on its way stays one, and why a call was refused stays said: only the form it was sent
    // from is gone (crates/skelpy-client/src/session.rs, `view`).
    screen(module, args = [], values = {}, arrived = false) {
      if (block) drop(block)
      block = null
      for (const name in e) delete e[name]
      for (const name in r) delete r[name]
      if (arrived) say('')
      bits = new Map(module.reads.map((what, at) => [what, 1 << Math.min(at + 1, 31)]))
      module.params.forEach((name, at) => at < args.length && (e[name] = args[at]))
      for (const name in values) w.give(name, values[name])
      w.of = module
      w.ask = w.comes = null
      begin()
      fill()
      kept = new Set([...module.params, ...Object.keys(module.starts)])
      dirty = 0
      return once(() => {
        begin()
        block = module.draw(w)
        put(app, block, null)
        if (arrived) queueMicrotask(arrive)
      })
    },
    // What the screen shows, by name: the values, and the rows of each flow by the name the window holds them by.
    // `show` gives all of them, and what it does not name is no more; `take` gives those that changed.
    show(values) {
      return once(() => {
        for (const name in r) if (!(name in values)) w.give(name, undefined)
        for (const name in e) if (!(name in values) && !kept.has(name)) w.give(name, undefined)
        w.take(values)
      })
    },
    take(values) {
      return once(() => {
        for (const name in values) w.give(name, values[name])
      })
    },
    give(name, value) {
      const rows = bits.has(`*${name}`)
      const into = rows ? r : e
      if (same(into[name], value)) return
      if (value === undefined) delete into[name]
      else into[name] = value
      dirty |= bit(rows ? `*${name}` : `=${name}`)
    },
    // The window goes: its screen leaves the page.
    close() {
      if (block) drop(block)
      block = null
      for (const [event, heard, capture] of hearing) app.removeEventListener(event, heard, capture)
    },
  }

  // The events of the page, each given to the elements it passes through, from the one it is on up to the screen:
  // they are listened to once for the whole page, so an element costs none.
  const through = (ev) => {
    const path = ev.composedPath()
    return path.slice(0, path.indexOf(app)).filter((node) => node instanceof Element)
  }
  // What the elements an event passes through do on it: whether the page is to do nothing more of its own, as
  // following a link, which it is when one of them does something on a click or on Enter.
  const act = (ev, event, path = through(ev)) =>
    once(() => {
      let handled = false
      for (const el of path) {
        if (!el[`$${event}`]) continue
        handled ||= event === 'click' || event === 'enter'
        does(el, `$${event}`)
      }
      if (handled) ev.preventDefault()
    })
  // What a control a person changed holds is given to the value `s-model` binds it to.
  const changed = (el) =>
    once(() => {
      if (!el.$model) return
      el.$model(typeof el.value === 'string' ? el.value : '')
    })
  const timers = new WeakMap()
  const hearing = [
    [
      'click',
      (ev) => {
        // A link opened in another tab, or saved, is the browser's to follow, and this window stays where it is.
        if ((ev.ctrlKey || ev.metaKey || ev.shiftKey || ev.altKey) && ev.target.closest('a[href]')) return
        act(ev, 'click')
      },
    ],
    [
      'change',
      (ev) => {
        changed(ev.target)
        act(ev, 'change')
      },
    ],
    // A form a person resets: the browser puts each control back to what its attributes say, which is nothing for
    // one bound to a value, so once that is done the window puts the form back to what it starts with.
    ['reset', (ev) => setTimeout(() => ev.defaultPrevented || !ev.target.$form || once(() => reset(ev.target)))],
    [
      'submit',
      (ev) => {
        // A view's form is sent by its actions, and never by the browser to an address.
        ev.preventDefault()
        act(ev, 'submit')
      },
    ],
    [
      'keydown',
      (ev) => {
        // The Enter that ends the composing of a word, as of Japanese, chooses it and sends nothing; Safari says it
        // by the code of the key alone.
        if (ev.key === 'Enter' && !ev.isComposing && ev.keyCode !== 229) act(ev, 'enter')
      },
    ],
    [
      'input',
      (ev) => {
        changed(ev.target)
        for (const el of through(ev)) {
          if (!el.$input) continue
          clearTimeout(timers.get(el))
          if (el.$live > 0) timers.set(el, setTimeout(() => act(ev, 'input', [el]), el.$live))
          else act(ev, 'input', [el])
        }
      },
    ],
  ]
  for (const [event, heard, capture] of hearing) app.addEventListener(event, heard, capture)
  return w
}
