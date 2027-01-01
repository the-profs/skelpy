// The common piece of every compiled screen: what a screen's own file does not say again. It makes the nodes of a
// template, keeps the rows of a list by their keys, and is the window: the names a screen reads, what a person does,
// the calls on their way, what the window says over its page, the name of the tab, and where the focus goes when the
// window comes to another place. It knows nothing of where the values come from: a host gives them, the page of an
// application that has its own server, or the connection to a Skelpy server (connection.js).
//
// A block that is drawn is a fragment: `a` and `b`, its first and last node, and `p(d)`, which draws again the parts
// that read what changed. `d` has a bit for each name the screen reads, and bit 1 for the row or the value a block is
// drawn for. Nothing is tracked while the page runs: the compiler wrote which part reads which name.
import { Some } from './kinds.js'

// The nodes of a template, parsed once and copied for each block drawn from it.
export const T = (html) => {
  const template = document.createElement('template')
  template.innerHTML = html
  return template.content
}

// A fragment put before a node of a parent, or at its end: all at once while it is still where it was made.
export function put(f, parent, before) {
  let node = f.a
  if (node.parentNode.nodeType === 11) return parent.insertBefore(node.parentNode, before)
  for (;;) {
    const next = node.nextSibling
    parent.insertBefore(node, before)
    if (node === f.b) return
    node = next
  }
}

export function rm(f) {
  let node = f.a
  for (;;) {
    const next = node.nextSibling
    node.remove()
    if (node === f.b) return
    node = next
  }
}

// An attribute as the template sets it: a Bool sets it or takes it away, but of ARIA, which says `true` or `false`;
// none takes it away; and anything else is the text a page shows of it.
export function attr(el, name, value, text) {
  if (value === true || value === false) value = name.startsWith('aria-') ? String(value) : value ? '' : null
  else if (value !== null) value = text(value)
  if (value === null) el.removeAttribute(name)
  else if (el.getAttribute(name) !== value) el.setAttribute(name, value)
}

// The rows of a list, each drawn once and kept by its key: a row that is the one it was is not drawn again, unless
// what it reads besides itself changed (`mask`); one that changed is drawn where it is; one that is new is made; and
// the rows are put in the order of the list, moving only those that are out of place.
export function each(anchor, make, key, mask) {
  let drawn = []
  const by = new Map()
  let turn = 0
  return (rows, d) => {
    const many = rows.length
    const next = new Array(many)
    let same = many === drawn.length
    turn += 1
    for (let at = 0; at < many; at++) {
      const row = rows[at]
      let k = key(row, at)
      let f = by.get(k)
      // Two rows of one key are two rows: the second is known by its key and its turn.
      while (f !== undefined && f.t === turn) f = by.get((k += '\u0000'))
      if (f === undefined) {
        f = make(row)
        f.k = k
        by.set(k, f)
        same = false
      } else if (f.v !== row) f.p(d | 1, row)
      else if (d & mask) f.p(d, row)
      f.v = row
      f.t = turn
      if (same && drawn[at] !== f) same = false
      next[at] = f
    }
    if (!same) {
      if (by.size > many) {
        for (const f of drawn) {
          if (f.t === turn) continue
          rm(f)
          by.delete(f.k)
        }
      }
      const parent = anchor.parentNode
      let before = anchor
      for (let at = many - 1; at >= 0; at--) {
        const f = next[at]
        if (f.b.nextSibling !== before) put(f, parent, before)
        before = f.a
      }
    }
    drawn = next
  }
}

// What Skelpy says of its own to a person, where the program wrote nothing (crates/skelpy-core/src/sentences.rs), in
// English: a build writes those of the languages of its page.
const SENTENCES = {
  unavailable: 'This cannot be done right now.',
  forbidden: 'This action is not allowed.',
  busy: 'Busy right now. Try again in a moment.',
  quota: 'Too many requests. Try again later.',
  too_few: 'Too few people to show this without revealing whose it is.',
  page: 'This page cannot be opened.',
}
export const sentence = (word) => SENTENCES[word] ?? SENTENCES.unavailable

// A window on `app`, which says what it says itself in `says`. The host is asked what the window cannot do alone:
// `call(name, args)`, which gives what became of the call, `{ok}`, `{reject}`, `{err}`, or `{failure}`; `go(name,
// args, within)` and `back()`; and `set(name, value)`, told each value the page sets. The host gives the window its
// screen, `show`, and what changed of what the screen reads, `take`.
export function open(app, says, host) {
  const named = document.title
  // What the screen reads, by its names.
  const e = {}
  // Why the last call of an effect was refused, when the screen says it itself, and the calls on their way.
  const refused = new Map()
  const out = new Map()
  let screen
  let drawn
  let place

  const say = (text) => {
    if (says.textContent !== text) says.textContent = text
  }
  says.addEventListener('click', () => say(''))
  // A view's form is sent by its actions, and never by the browser to an address.
  app.addEventListener('submit', (event) => event.preventDefault())

  // The page is named as its view says, by a `<title>`, or else by its first heading.
  const entitle = () => {
    const own = app.querySelector('title') ?? app.querySelector('h1')
    const title = own?.textContent.trim().replace(/\s+/g, ' ') || named
    if (document.title !== title) document.title = title
  }
  // A window that came to another place puts the focus at its start, as a page that loads does.
  const arrive = () => {
    if (document.activeElement?.closest('dialog[open]')) return
    const at = app.querySelector('h1') ?? app.querySelector('h2, main') ?? app
    if (!at.matches('a[href], button, input, select, textarea, [tabindex]')) at.setAttribute('tabindex', '-1')
    at.focus({ preventScroll: true })
    scrollTo(0, 0)
  }
  const paint = (d) => {
    drawn.p(d)
    if (d & screen.t) entitle()
  }
  const bit = (name) => screen.n[name] | 0

  const w = {
    e,
    // A value the page sets: what reads it is drawn again at once.
    s(name, value) {
      if (e[name] === value) return
      e[name] = value
      host.set?.(name, value)
      paint(bit(name))
    },
    r: (effect) => refused.get(effect) ?? null,
    n: (effect) => out.has(effect),
    // A call of an effect, from a form when it is sent from one: a form sends one call at a time, and is put back
    // to what it starts with when its call is done.
    c(effect, args, form) {
      if (form?.o) return
      say('')
      const at = drawn
      let d = refused.delete(effect) ? bit(`!${effect}`) : 0
      out.set(effect, (out.get(effect) ?? 0) + 1)
      if (form) form.o = true
      host.call(effect, args).then((answer) => {
        const left = out.get(effect) - 1
        if (left) out.set(effect, left)
        else out.delete(effect)
        let d = bit(`?${effect}`)
        if (form) form.o = false
        if ('ok' in answer) {
          if (form && drawn === at) form.r()
        } else {
          const why = 'err' in answer ? answer.err : (answer.reject ?? sentence(answer.failure))
          // The screen says it itself when it reads `refusal` of the effect, as the text or as the `err` it gives.
          const reads = screen.r[effect]
          if (reads !== undefined && reads !== (typeof why === 'string')) {
            refused.set(effect, new Some(why))
            d |= bit(`!${effect}`)
          } else say(typeof why === 'string' ? why : sentence('unavailable'))
        }
        if (d) paint(d)
      })
      d |= bit(`?${effect}`)
      if (d) paint(d)
    },
    g(name, args, within) {
      say('')
      host.go(name, args, within)
    },
    b() {
      say('')
      host.back()
    },
    say,
    // The screen the window is at, with the values it reads: drawn anew when the window came to another place, and
    // else drawn again where what it reads changed.
    show(next, env, at) {
      if (screen === next && place === at) return w.take(env)
      const came = screen !== undefined
      if (drawn) rm(drawn)
      for (const name in e) delete e[name]
      Object.assign(e, next.k, env)
      refused.clear()
      say('')
      screen = next
      place = at
      drawn = next.m(w)
      put(drawn, app, null)
      entitle()
      // At the next frame, as the window of today, which draws then: what the server sends right after the screen,
      // as the rows a heading is drawn for, is there by then.
      if (came) requestAnimationFrame(arrive)
    },
    take(changes) {
      let d = 0
      for (const name in changes) {
        e[name] = changes[name]
        d |= bit(name)
      }
      if (d) paint(d)
    },
  }
  return w
}
