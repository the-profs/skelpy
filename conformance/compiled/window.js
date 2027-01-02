// What a window holds that a page drawn from values does not show (docs/design/compiled.md, "The screens"): the rows
// of a list kept by their keys and moved only when out of their order, a side left when its condition did not
// answer, the values a window starts, keeps and lets go, what a person does, and the calls on their way. Each thing
// is a sentence and a function that throws when it is not held, given the sources a compiled screen is drawn with
// (crates/skelpy-front/js). A page of `scripts/screens.ts` runs them, in each browser, and again with each mistake
// of `mistakes.js` that no page of a program says.

const check = (held, what = 'it is not') => {
  if (!held) throw new Error(what)
}
const HEX = '0123456789abcdef0123456789abcdef'

// A list drawn as the compiler writes one: each row an element that says the name of its row, in a block that
// notes what it is told. It counts the rows that were on the page and were put elsewhere.
const listed = (front, inside = 0, key = (row) => front.K(row.id)) => {
  const parent = document.createElement('ul')
  const made = []
  const told = []
  let moved = 0
  for (const how of ['insertBefore', 'moveBefore']) {
    if (!parent[how]) continue
    parent[how] = function (node, before) {
      if (node.parentNode === this) moved++
      return Element.prototype[how].call(this, node, before)
    }
  }
  const rows = front.each(
    parent,
    null,
    (row) => {
      const el = document.createElement('li')
      const block = {
        a: el,
        b: el,
        p(d, now) {
          told.push(d)
          el.textContent = now.name
        },
      }
      made.push(row.name)
      block.p(-1, row)
      told.pop()
      return block
    },
    key,
    inside,
  )
  return { parent, rows, made, told, moved: () => moved, names: () => [...parent.children].map((el) => el.textContent).join(' ') }
}
const row = (id, name = id) => ({ id, name })
const named = (ids) => [...ids].map((id) => row(id))

// A screen as the compiler writes one, which draws a paragraph and notes the bits it is drawn with.
const screened = (reads, params = [], starts = {}) => {
  const drawn = []
  const draw = () => {
    const el = document.createElement('p')
    return { a: el, b: el, p: (d) => drawn.push(d) }
  }
  return { drawn, module: { reads, params, starts, draw } }
}
// A window in an element of the page, which is taken away with what the window put beside it once the thing is held.
const put = []
const opened = (front, host, says) => {
  const app = document.createElement('div')
  document.body.append(app)
  put.push(app)
  if (says) put.push(says)
  return front.open(app, host, says)
}

// A screen with a button, a field bound to the value `text`, and a form with a button inside, which says in `said`
// what its page reads of the calls of `save`: whether one is on its way, and why the last was refused.
const acted = (front, reads = ['=text', '?save', '!save']) => {
  const said = { pending: null, refused: null, resets: 0 }
  const parts = {}
  const draw = (w) => {
    const el = document.createElement('main')
    el.innerHTML = '<a href="#elsewhere"><button type="button">save</button></a><input><form><input><button type="button">send</button></form>'
    const [link, field, form] = el.children
    Object.assign(parts, { el, link, button: link.firstChild, field, form, inner: form.firstChild, send: form.lastChild })
    parts.button.$click = () => w.c('save', [1, 'a'], parts.button)
    parts.button.$enter = () => w.c('save', [2], parts.button)
    parts.field.$model = (v) => w.s('text', v)
    parts.form.$form = () => said.resets++
    parts.send.$click = () => w.c('save', [3], parts.send)
    const block = {
      a: el,
      b: el,
      p(d) {
        if (d & 2) front.C(field, front.S(w.e.text))
        said.pending = w.q('save', [])
        said.refused = w.f('save', [])
      },
    }
    block.p(-1)
    return block
  }
  return { said, parts, module: { reads, params: [], starts: { text: () => '' }, draw } }
}
// A screen that may ask the engine, as the compiler writes one: a paragraph that shows what `say` gives, and a button
// that gives `save` what `give` does. What the screen gives the engine comes when the test says, each time it is asked
// for (`came`), and `answer` is what the engine gives of a place and what is bound around it: a value, or a stop.
const asking = (front, { say, give = () => 0, starts = {}, reads = ['=n'], answer = () => 'of the engine' }) => {
  const parts = {}
  const shown = []
  const came = []
  const calls = []
  const ask = (w, at, ...bound) => {
    calls.push([at, ...bound].join())
    const { value, stop = null, binds = [] } = Object(answer(at, ...bound, w))
    ask.b = binds
    ask.s = stop
    return stop === null ? (value ?? answer(at, ...bound, w)) : undefined
  }
  const more = () =>
    new Promise((come, fail) => came.push({ come: () => come({ given: 'what it gives', load: async (given) => (calls.push(given), ask) }), fail }))
  const draw = (w) => {
    const el = document.createElement('main')
    el.innerHTML = '<p> </p><button type="button">save</button>'
    const text = el.firstChild.firstChild
    parts.button = el.lastChild
    parts.button.$click = () => w.c('save', [give(w)], parts.button)
    let last
    let t
    const block = {
      a: el,
      b: el,
      p(d) {
        try {
          if ((t = say(w, d)) !== last) text.data = last = t
        } catch (stop) {
          w.x(stop)
        }
        shown.push(text.data)
      },
    }
    block.p(-1)
    return block
  }
  return { parts, shown, came, calls, text: () => shown.at(-1), module: { reads, params: [], starts, draw, more } }
}
// What the page says to who reads its console, while this is done.
const quiet = async (work) => {
  const said = []
  const { error } = console
  console.error = (what) => said.push(String(what?.message ?? what))
  try {
    await work()
  } finally {
    console.error = error
  }
  return said
}
// A host whose calls are answered when the test says.
const hosted = () => {
  const calls = []
  const sets = []
  return {
    calls,
    sets,
    host: {
      call: (name, args) => new Promise((answer, fail) => calls.push({ name, args, answer, fail })),
      set: (name, value) => sets.push([name, value]),
      sentence: (word) => `the sentence of ${word}`,
    },
  }
}
// A click, and whether the page stopped what the browser does of its own on it, which is then stopped here.
const click = (el, how = {}) => {
  let stopped = false
  const after = (ev) => {
    stopped = ev.defaultPrevented
    ev.preventDefault()
  }
  document.addEventListener('click', after)
  el.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, composed: true, ...how }))
  document.removeEventListener('click', after)
  return { defaultPrevented: stopped }
}
// What was asked to be done next, promises and all, is done.
const settled = () => new Promise((done) => setTimeout(done))

const things = [
  [
    'the rows of a list are kept by their keys, each told its new value, and those out of their order alone are moved',
    (front) => {
      const list = listed(front)
      list.rows(named('abcde'), -1)
      const nodes = [...list.parent.children]
      list.rows(named('eabcd'), 2)
      check(list.names() === 'e a b c d', `the rows are ${list.names()}`)
      check(list.made.length === 5, 'a row that was kept was made again')
      check([...list.parent.children].every((el) => nodes.includes(el)), 'an element is another')
      check(list.moved() === 1, `${list.moved()} rows were moved, and one was out of its order`)
      check(list.told.join() === '3,3,3,3,3', `the rows were told ${list.told.join()}`)
    },
  ],
  [
    'a row that is the row it was is told only what changed outside it, when it reads that',
    (front) => {
      const list = listed(front, 4)
      const rows = named('ab')
      list.rows(rows, -1)
      list.rows([...rows], 2)
      check(list.told.length === 0, 'a row was told of a change it does not read')
      list.rows([...rows], 4)
      check(list.told.join() === '4,4', `the rows of another list were told ${list.told.join()}`)
      const same = [...rows]
      list.rows(same, 2)
      list.told.length = 0
      list.rows(same, 2)
      check(list.told.length === 0, 'a row of the same list was told of a change it does not read')
      list.rows(same, 4)
      check(list.told.join() === '4,4', `the rows of the same list were told ${list.told.join()}`)
    },
  ],
  [
    'two rows of one key are two rows, and each is kept',
    (front) => {
      const list = listed(front)
      list.rows([row('a', 'a1'), row('a', 'a2'), row('b')], -1)
      check(list.names() === 'a1 a2 b', `the rows are ${list.names()}`)
      const [one, two, three] = list.parent.children
      list.rows([row('b'), row('a', 'a1'), row('a', 'a2')], -1)
      const now = [...list.parent.children]
      check(list.names() === 'b a1 a2', `the rows are then ${list.names()}`)
      check(list.made.length === 3 && now[0] === three && now[1] === one && now[2] === two, 'a row is another element')
      list.rows([row(1, 'one'), row('1', 'text')], -1)
      const [number, text] = list.parent.children
      list.rows([row('1', 'text'), row(1, 'one')], -1)
      check(list.parent.children[0] === text && list.parent.children[1] === number, 'a number and its digits are one key')
    },
  ],
  [
    'the rows at the start and at the end of a list that are the rows they were stand, and no key is asked of them',
    (front) => {
      const asked = []
      const list = listed(front, 0, (one) => (asked.push(one.name), front.K(one.id)))
      const rows = named('abcdefg')
      list.rows(rows, -1)
      const nodes = [...list.parent.children]
      const drawn = (next, names, keys, made, what) => {
        asked.length = 0
        list.told.length = 0
        list.rows(next, 2)
        check(list.names() === names, `${what}: the rows are ${list.names()}`)
        check(asked.join() === keys, `${what}: a key was asked of ${asked.join() || 'no row'}`)
        check(list.made.length === made && list.moved() === 0, `${what}: a row that stands was made or moved`)
        return next
      }
      // A row whose value is another, where it stood.
      let next = [...rows]
      next[3] = row('d', 'D')
      drawn(next, 'a b c D e f g', 'D', 7, 'a row changed')
      check(list.told.join() === '3', `a row changed: the rows were told ${list.told.join()}`)
      check([...list.parent.children].every((el, at) => el === nodes[at]), 'a row changed: an element is another')
      // One that comes among them, one that goes, and two that take the place of each other.
      next = drawn([...next.slice(0, 2), row('x'), ...next.slice(2)], 'a b x c D e f g', 'x', 8, 'a row came')
      next = drawn(next.filter((one) => one.id !== 'e'), 'a b x c D f g', '', 8, 'a row went')
      check(nodes[4].parentNode === null, 'a row went: its element is on the page')
      const turned = [...next]
      turned[3] = next[4]
      turned[4] = next[3]
      asked.length = 0
      list.rows(turned, 2)
      check(list.names() === 'a b x D c f g' && list.moved() === 1, `two rows turned: the rows are ${list.names()}`)
      check(asked.join() === 'D,c' && list.made.length === 8, `two rows turned: a key was asked of ${asked.join()}`)
      // What the list holds then is what the next change is of: the row at the end, the first, and one between.
      for (const [at, names] of [[6, 'a b x D c f G'], [0, 'A b x D c f G'], [3, 'A b x D3 c f G']]) {
        next = [...(at === 6 ? turned : next)]
        next[at] = row(next[at].id, names.split(' ')[at])
        asked.length = 0
        list.told.length = 0
        list.rows(next, 2)
        check(list.names() === names && list.moved() === 1, `after these: the rows are ${list.names()}`)
        check(asked.join() === names.split(' ')[at], `after these: a key was asked of ${asked.join()}`)
        check(list.told.join() === '3' && list.made.length === 8, 'after these: a row that stands was drawn or made')
      }
    },
  ],
  [
    'the rows that stand are told what changed outside them when they read that, as those moved are',
    (front) => {
      const list = listed(front, 4)
      const rows = named('abc')
      list.rows(rows, -1)
      const told = (next, d) => {
        list.told.length = 0
        list.rows(next, d)
        return list.told.sort().join()
      }
      const first = [row('a', 'A'), rows[1], rows[2]]
      check(told(first, 2) === '3', `rows that read nothing of a change were told ${list.told.join()}`)
      const last = [first[0], first[1], row('c', 'C')]
      check(told(last, 4) === '4,4,5', `the rows before one that changed were told ${list.told.join()}`)
      const again = [row('a'), last[1], last[2]]
      check(told(again, 4) === '4,4,5', `the rows after one that changed were told ${list.told.join()}`)
      check(told([again[2], again[1], again[0]], 4) === '4,4,4', `rows in another order were told ${list.told.join()}`)
      check(list.names() === 'C b a' && list.made.length === 3, `the rows are ${list.names()}`)
    },
  ],
  [
    'the rows of a list without keys are kept by their places',
    (front) => {
      const list = listed(front, 0, null)
      const rows = named('abc')
      list.rows(rows, -1)
      const nodes = [...list.parent.children]
      const next = [rows[0], rows[1], row('c', 'C')]
      list.rows(next, 2)
      check(list.names() === 'a b C' && list.told.join() === '3', `a row changed: the rows are ${list.names()}`)
      check(list.made.length === 3, 'a row changed: a row that was kept was made again')
      // The rows after the first are the rows they were, and each is drawn at the place before its own.
      list.told.length = 0
      list.rows([next[1], next[2]], 2)
      check(list.names() === 'b C' && list.told.join() === '3,3', `the first went: the rows are ${list.names()}`)
      const now = [...list.parent.children]
      check(now[0] === nodes[0] && now[1] === nodes[1], 'the first went: a row is not the element of its place')
      list.rows([next[1], next[2], next[0]], 2)
      check(list.names() === 'b C a' && list.made.length === 4, `a row came: the rows are ${list.names()}`)
      check(list.moved() === 0, 'a row without a key was moved')
    },
  ],
  [
    'a list that is no list leaves the rows as they are',
    (front) => {
      const list = listed(front)
      list.rows(named('ab'), -1)
      list.rows(undefined, -1)
      check(list.names() === 'a b', `the rows are ${list.names()}`)
    },
  ],
  [
    'a key that stops leaves the rows as they are, and the list is drawn once it does not',
    (front, kinds, values) => {
      let stops = true
      const list = listed(front, 0, (one) => (stops && one.id === 'b' ? values.bail('a key') : front.K(one.id)))
      list.rows(named('x'), -1)
      const next = named('ab')
      let stopped = false
      try {
        list.rows(next, -1)
      } catch (stop) {
        stopped = stop instanceof values.Engine
      }
      check(stopped && list.names() === 'x', `the rows are ${list.names()}`)
      stops = false
      list.rows(next, -1)
      check(list.names() === 'a b', `the rows are then ${list.names()}`)
    },
  ],
  [
    'a key is a text, a number, or a Bool as it is, and the digits of a larger number, the name of a tag, an identity, or those of a tuple one after the other',
    (front, kinds, values) => {
      const { K } = front
      check(K('a') === 'a' && K(3) === 3 && K(true) === true, 'a text, a number or a Bool is another')
      check(K(10n ** 20n) === '100000000000000000000', 'a number past the small ones')
      check(K(new kinds.Id(HEX)) === HEX && K(new kinds.Tag('Jam')) === 'Jam', 'an identity or a tag')
      const pair = (a, b) => K(new kinds.Tuple([a, b]))
      check(pair(1, 23) !== pair(12, 3) && pair(1, 23) === pair(1, 23), 'two tuples')
      check(pair(new kinds.Id(HEX), new kinds.Tag('Jam')) === `${HEX}\u0001Jam`, 'a tuple of an identity and a tag')
      let stopped = false
      try {
        K({})
      } catch (stop) {
        stopped = stop instanceof values.Engine
      }
      check(stopped, 'a key of another kind did not stop')
    },
  ],
  [
    'a condition that did not answer leaves the side it drew',
    (front) => {
      const parent = document.createElement('div')
      const side = (text) => () => {
        const el = document.createElement('b')
        el.textContent = text
        return { a: el, b: el, p() {} }
      }
      const cond = front.when(parent, null, side('yes'), side('no'))
      cond(true, -1)
      cond(undefined, -1)
      check(parent.textContent === 'yes', `the page says ${parent.textContent}`)
      cond(false, -1)
      check(parent.textContent === 'no', `the page then says ${parent.textContent}`)
    },
  ],
  [
    'a value given again as it is draws nothing, and two identities of one value are one value',
    (front, kinds) => {
      const screen = screened(['=id', '=n'])
      const w = opened(front)
      w.screen(screen.module, [], { id: new kinds.Id(HEX), n: 1 })
      w.take({ id: new kinds.Id(HEX), n: 1 })
      check(screen.drawn.length === 0, `the screen was drawn with ${screen.drawn.join()}`)
      w.take({ n: 2 })
      check(screen.drawn.join() === '4', `another value drew ${screen.drawn.join()}`)
    },
  ],
  [
    'a screen drawn in place of another has none of its values and none of its rows',
    (front) => {
      const [one, other] = [screened(['=a', '*rows']), screened(['=b', '*rows'])]
      const w = opened(front)
      w.screen(one.module, [], { a: 1, rows: [1] })
      w.screen(other.module, [], { b: 2 })
      check(!('a' in w.e) && w.e.b === 2, 'a value of the screen before is there')
      check(!('rows' in w.r), 'the rows of the screen before are there')
    },
  ],
  [
    'what a window is shown no more is no more, a value or the rows of a flow, and what the window keeps itself stays',
    (front) => {
      const screen = screened(['=a', '=b', '*rows', '=kept'], ['given'], { kept: () => 'start' })
      const w = opened(front)
      w.screen(screen.module, [7], { a: 1, b: 2, rows: [1] })
      w.show({ a: 1 })
      check(!('b' in w.e), 'a value shown no more is there')
      check(!('rows' in w.r), 'rows shown no more are there')
      check(screen.drawn.join() === '12', `what went drew ${screen.drawn.join()}`)
      check(w.e.kept === 'start' && w.e.given === 7, 'a value the window keeps went')
      w.screen(screen.module, [7], { a: 1, kept: 'given' })
      w.show({ a: 1 })
      check(w.e.kept === 'given', 'a value the window keeps, and was given, went')
    },
  ],
  [
    'a value the window keeps starts as its screen says, from those before it, unless it was given',
    (front) => {
      const screen = screened(['=kept', '=after'], [], { kept: () => 'start', after: (e) => `${e.kept}!` })
      const w = opened(front)
      w.screen(screen.module)
      check(w.e.kept === 'start' && w.e.after === 'start!', `they start as ${w.e.kept} and ${w.e.after}`)
      w.screen(screen.module, [], { kept: 'given' })
      check(w.e.kept === 'given' && w.e.after === 'given!', `given one, they are ${w.e.kept} and ${w.e.after}`)
    },
  ],
  [
    'a value whose start stops is not there, which the window is told, and the others start',
    (front, kinds, values) => {
      const screen = screened([], [], { bad: () => values.bail('a start'), good: () => 1 })
      const w = opened(front)
      const stops = []
      w.x = (stop) => stops.push(stop.message)
      w.screen(screen.module)
      check(!('bad' in w.e) && w.e.good === 1 && stops.join() === 'a start', `the stops are ${stops.join()}`)
    },
  ],
  [
    'what a screen is opened with is kept by the names it says',
    (front) => {
      const screen = screened([], ['room', 'day'])
      const w = opened(front)
      w.screen(screen.module, [3, 4])
      check(w.e.room === 3 && w.e.day === 4, `it holds ${w.e.room} and ${w.e.day}`)
      w.screen(screen.module)
      check(!('room' in w.e), 'a name it was not opened with is there')
    },
  ],
  [
    'each of the first thirty things a screen reads has a bit, and those after them share one',
    (front) => {
      const screen = screened(Array.from({ length: 40 }, (_, at) => `=v${at}`))
      const w = opened(front)
      w.screen(screen.module)
      w.take({ v3: 1 })
      w.take({ v29: 1 })
      w.take({ v30: 1 })
      w.take({ v35: 1 })
      check(screen.drawn.join() === [1 << 4, 1 << 30, 1 << 31, 1 << 31].join(), `they drew ${screen.drawn.join()}`)
    },
  ],
  [
    'a click is given to the elements it passes through, and the page then does nothing of its own',
    (front) => {
      const screen = acted(front)
      const w = opened(front, {})
      w.screen(screen.module)
      const order = []
      screen.parts.button.$click = () => order.push('button')
      screen.parts.link.$click = () => order.push('link')
      const ev = click(screen.parts.button)
      check(order.join() === 'button,link', `it was given to ${order.join()}`)
      check(ev.defaultPrevented, 'the link was followed')
      check(!click(screen.parts.field).defaultPrevented, 'a click nothing does anything on was stopped')
      const app = put[put.length - 1]
      w.close()
      const late = document.createElement('button')
      late.$click = () => order.push('late')
      app.append(late)
      order.length = 0
      click(late)
      check(app.children.length === 1 && order.length === 0, 'a window that went left its screen, or still hears its page')
    },
  ],
  [
    'a link clicked with a key that opens it elsewhere is the browser to follow',
    (front) => {
      const screen = acted(front)
      const w = opened(front, {})
      w.screen(screen.module)
      let done = 0
      screen.parts.button.$click = () => done++
      for (const key of ['ctrlKey', 'metaKey', 'shiftKey', 'altKey']) check(!click(screen.parts.button, { [key]: true }).defaultPrevented, key)
      check(done === 0, 'the page did what the click does')
      screen.parts.send.$click = () => done++
      click(screen.parts.send, { ctrlKey: true })
      check(done === 1, 'a button that is in no link was not clicked')
    },
  ],
  [
    'Enter does what an element does on it, and not while it ends the composing of a word',
    (front) => {
      const screen = acted(front)
      const w = opened(front, {})
      w.screen(screen.module)
      let done = 0
      screen.parts.button.$enter = () => done++
      const key = (how) => {
        const ev = new KeyboardEvent('keydown', { bubbles: true, cancelable: true, composed: true, ...how })
        screen.parts.button.dispatchEvent(ev)
        return ev
      }
      check(key({ key: 'Enter' }).defaultPrevented && done === 1, 'Enter did nothing')
      key({ key: 'Enter', isComposing: true })
      key({ key: 'Enter', keyCode: 229 })
      key({ key: 'a' })
      check(done === 1, 'another key, or the Enter of a word, did it')
    },
  ],
  [
    'what a person types is given to the value a control is bound to, and the control is told the value only when the program made it another',
    (front) => {
      const screen = acted(front)
      const told = hosted()
      const w = opened(front, told.host)
      w.screen(screen.module)
      const { field } = screen.parts
      let written = 0
      const value = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')
      Object.defineProperty(field, 'value', {
        get: () => value.get.call(field),
        set(text) {
          written++
          value.set.call(field, text)
        },
      })
      const types = (text, event = 'input') => {
        value.set.call(field, text)
        field.dispatchEvent(new Event(event, { bubbles: true, composed: true }))
      }
      types('plum')
      check(w.e.text === 'plum' && told.sets.join() === 'text,plum', `the value is ${w.e.text}`)
      check(written === 0, 'the control was told what the person typed')
      w.take({ text: 'plum' })
      check(written === 0, 'the control was told the value it holds')
      w.take({ text: 'quince' })
      check(field.value === 'quince' && written === 1, 'the control was not told another value')
      types('lime', 'change')
      check(w.e.text === 'lime' && written === 1, `a change gave ${w.e.text}`)
      w.take({ text: 'quince' })
      check(field.value === 'quince', 'the control was not told the value it was told before the person typed')
    },
  ],
  [
    'a call is on its way until it is answered, with what it was given first, and the page is drawn at each',
    async (front) => {
      const screen = acted(front)
      const told = hosted()
      const w = opened(front, told.host)
      w.screen(screen.module)
      click(screen.parts.button)
      check(screen.said.pending === true, 'the page does not say the call is on its way')
      check(w.q('save', [1]) && w.q('save', [1, 'a']) && !w.q('save', [2]) && !w.q('save', ['a']) && !w.q('other', []), 'a call is told by what it was given first')
      await settled()
      check(told.calls.length === 1 && told.calls[0].name === 'save' && told.calls[0].args.join() === '1,a', 'the host was not asked')
      told.calls[0].answer()
      await settled()
      check(screen.said.pending === false && !w.q('save', []), 'the call is still on its way')
    },
  ],
  [
    'why a call was refused is read by the page that reads it, until the effect is called again',
    async (front, kinds) => {
      const screen = acted(front)
      const told = hosted()
      const says = document.createElement('p')
      const w = opened(front, told.host, says)
      w.screen(screen.module)
      click(screen.parts.button)
      await settled()
      told.calls[0].answer({ refused: 'no room' })
      await settled()
      check(screen.said.refused instanceof kinds.Some && screen.said.refused.value === 'no room', 'the page does not read why')
      check(w.f('save', [1]) instanceof kinds.Some && w.f('save', [2]) === null, 'why is told by what the call was given first')
      check(says.textContent === '', `the window says ${says.textContent} over a page that reads why`)
      click(screen.parts.button)
      check(screen.said.refused === null, 'why stays when the effect is called again')
      await settled()
      told.calls[1].fail(new Error('the network'))
      await settled()
      check(screen.said.refused?.value === 'the sentence of unavailable', `a call that failed says ${screen.said.refused?.value}`)
    },
  ],
  [
    'a page that does not read why a call was refused has the window say it, until a person does something more',
    async (front) => {
      const screen = acted(front, ['=text', '?save'])
      const told = hosted()
      const says = document.createElement('p')
      const w = opened(front, told.host, says)
      w.screen(screen.module)
      click(screen.parts.button)
      await settled()
      told.calls[0].answer({ refused: 'no room' })
      await settled()
      check(says.textContent === 'no room', `the window says ${says.textContent}`)
      click(screen.parts.button)
      check(says.textContent === '', 'what the window said stays at the next call')
      await settled()
      told.calls[1].answer({ failed: 'offline' })
      await settled()
      check(says.textContent === 'the sentence of offline', `a call that failed says ${says.textContent}`)
      says.click()
      check(says.textContent === '', 'a click on what the window says leaves it')
      const alone = document.createElement('p')
      const other = acted(front, ['=text'])
      opened(front, {}, alone).screen(other.module)
      click(other.parts.button)
      await settled()
      check(alone.textContent === 'unavailable', `a host that makes no calls has the window say ${alone.textContent}`)
    },
  ],
  [
    'why a call was refused is kept for each of what the effect was given first, and the last call of the effect says what its page reads',
    async (front) => {
      const screen = acted(front)
      const told = hosted()
      const w = opened(front, told.host)
      w.screen(screen.module)
      const why = (first) => w.f('save', first)?.value ?? null
      for (const [given, refused] of [[1, 'one'], [2, 'two']]) {
        w.c('save', [given], screen.parts.button)
        await settled()
        told.calls.pop().answer({ refused })
        await settled()
      }
      check(why([1]) === 'one' && why([2]) === 'two' && why([]) === 'two', `after two calls refused: ${why([1])}, ${why([2])}, ${why([])}`)
      w.c('save', [3], screen.parts.button)
      check(why([]) === null && why([1]) === 'one' && why([2]) === 'two', `after a call that is on its way: ${why([])}, ${why([1])}, ${why([2])}`)
      w.c('save', [1], screen.parts.button)
      check(why([1]) === null && why([2]) === 'two', `after the first is made again: ${why([1])}, ${why([2])}`)
      await settled()
      for (const call of told.calls) call.answer()
      await settled()
      w.c('save', [2], screen.parts.button)
      check(why([2]) === null && why([]) === null, `after each is made again: ${why([2])}, ${why([])}`)
    },
  ],
  [
    'a window remembers what was said of its last thousand calls',
    async (front) => {
      const screen = acted(front)
      const told = hosted()
      const w = opened(front, told.host)
      w.screen(screen.module)
      for (let given = 0; given <= 1000; given++) w.c('save', [given], screen.parts.button)
      await settled()
      for (const call of told.calls) call.answer({ refused: 'full' })
      await settled()
      check(w.f('save', [0]) === null, 'why the first of a thousand and one calls was refused is kept')
      check(w.f('save', [1])?.value === 'full' && w.f('save', [1000])?.value === 'full', 'why one of the last thousand was refused is not')
    },
  ],
  [
    'a call made inside a form is made once at a time, and the form is put back when it commits, not when it is refused',
    async (front) => {
      const screen = acted(front)
      const told = hosted()
      const w = opened(front, told.host)
      w.screen(screen.module)
      click(screen.parts.send)
      click(screen.parts.send)
      await settled()
      check(told.calls.length === 1, `${told.calls.length} calls were made`)
      told.calls[0].answer({ refused: 'no' })
      await settled()
      check(screen.said.resets === 0, 'a form whose call was refused was put back')
      click(screen.parts.send)
      await settled()
      check(told.calls.length === 2, 'a form whose call was answered makes no other')
      screen.parts.inner.$given = 'typed'
      told.calls[1].answer()
      await settled()
      check(screen.said.resets === 1 && screen.parts.inner.$given === undefined, 'the form was not put back')
      click(screen.parts.button)
      click(screen.parts.button)
      await settled()
      check(told.calls.length === 4, 'a call outside a form waits for the one before it')
      told.calls[2].answer({ refused: 'first' })
      await settled()
      check(screen.said.refused?.value === 'first', 'the second call of a button let go of the first')
    },
  ],
  [
    'a call made as a person types lets go of the one made before it from the same control',
    async (front) => {
      const screen = acted(front)
      const told = hosted()
      const w = opened(front, told.host)
      w.screen(screen.module)
      const { field } = screen.parts
      let typed = 0
      field.$input = () => w.c('save', [++typed], field, true)
      const types = () => field.dispatchEvent(new Event('input', { bubbles: true, composed: true }))
      types()
      types()
      check(w.q('save', [2]) && !w.q('save', [1]), 'the call made before is on its way')
      await settled()
      told.calls[0].answer({ refused: 'late' })
      await settled()
      check(screen.said.refused === null && w.q('save', [2]), 'the answer to the call let go was heard')
      // What the same control calls otherwise, as on Enter, neither lets go of a call nor is let go.
      told.calls[1].answer()
      await settled()
      w.c('save', ['entered'], field)
      types()
      check(w.q('save', ['entered']) && w.q('save', [3]), 'a call that was typed let go of one that was not')
      w.c('save', ['again'], field)
      check(w.q('save', [3]) && w.q('save', ['again']), 'a call that was not typed let go of one that was')
      field.$live = 30
      types()
      types()
      check(typed === 3, 'a control that waits called as the person typed')
      await new Promise((done) => setTimeout(done, 80))
      check(typed === 4, `a control that waits called ${typed - 3} times once the person stopped`)
    },
  ],
  [
    'a block that holds a heading names the page again when it comes, is put elsewhere, and goes',
    (front) => {
      // Rows that are each a heading no part writes, as the compiler writes a heading with no hole: the block says
      // that it holds one, and nothing else tells the window.
      const module = {
        reads: ['*shelf'],
        params: [],
        starts: {},
        draw(w) {
          const el = document.createElement('main')
          const rows = front.each(
            el,
            null,
            (row) => {
              const heading = document.createElement('h1')
              heading.textContent = row.name
              return { a: heading, b: heading, n: 1, p() {} }
            },
            (row) => front.K(row.id),
            0,
          )
          const block = { a: el, b: el, p: (d) => d & 2 && rows(front.R(w.r, 'shelf'), d) }
          block.p(-1)
          return block
        },
      }
      const title = document.title
      const w = opened(front, {})
      w.screen(module, [], {})
      check(document.title === title, `a page with no heading is named ${document.title}`)
      w.take({ shelf: named('ab') })
      check(document.title === 'a', `two headings came, and the page is named ${document.title}`)
      w.take({ shelf: named('ba') })
      check(document.title === 'b', `the second heading was put first, and the page is named ${document.title}`)
      w.take({ shelf: named('a') })
      check(document.title === 'a', `the first heading went, and the page is named ${document.title}`)
      w.take({ shelf: [] })
      check(document.title === title, `no heading is left, and the page is named ${document.title}`)
    },
  ],
  [
    'a window that came from another screen puts the focus at the start of this one, and the page at its top',
    async (front) => {
      const headed = (tag, html) => ({
        reads: [],
        params: [],
        starts: {},
        draw() {
          const el = document.createElement(tag)
          el.innerHTML = html
          return { a: el, b: el, p() {} }
        },
      })
      const w = opened(front, {})
      const app = put[put.length - 1]
      document.body.style.minHeight = '5000px'
      try {
        window.scrollTo(0, 300)
        w.screen(headed('main', '<h2>before</h2><h1>Jars</h1>'))
        await settled()
        check(!app.contains(document.activeElement) && window.scrollY > 0, 'a screen that opens with its page took the focus, or put the page at its top')
        w.screen(headed('main', '<h2>before</h2><h1>Jars</h1>'), [], {}, true)
        await settled()
        const heading = app.querySelector('h1')
        check(document.activeElement === heading && heading.getAttribute('tabindex') === '-1', 'the focus is not on the first heading')
        check(window.scrollY === 0, 'the page is not at its top')
        w.screen(headed('section', '<p>no first heading</p><h2 tabindex="0">Shelf</h2>'), [], {}, true)
        await settled()
        const second = app.querySelector('h2')
        check(document.activeElement === second && second.getAttribute('tabindex') === '0', 'the focus is not on the heading there is')
        w.screen(headed('main', '<p>no heading</p>'), [], {}, true)
        await settled()
        check(document.activeElement === app.querySelector('main'), 'the focus is not on the screen')
        w.screen(headed('section', '<p>no heading, and no screen that says it is one</p>'), [], {}, true)
        await settled()
        check(document.activeElement === app, 'the focus is not on the element of the window')
        const dialog = document.createElement('dialog')
        dialog.innerHTML = '<button>close</button>'
        dialog.setAttribute('open', '')
        document.body.append(dialog)
        put.push(dialog)
        dialog.firstChild.focus()
        w.screen(headed('main', '<h1>Jars</h1>'), [], {}, true)
        await settled()
        check(document.activeElement === dialog.firstChild, 'the focus left a dialog that is open')
      } finally {
        document.body.style.minHeight = ''
      }
    },
  ],
  [
    'an effect the host says still waits is on its way for the page that reads it, which is drawn again when the host says that changed',
    (front) => {
      const screen = acted(front)
      const waits = new Set()
      const w = opened(front, { waits: (name) => waits.has(name) })
      w.screen(screen.module)
      check(screen.said.pending === false, 'an effect that waits for nothing is on its way')
      waits.add('save')
      w.wake(['other'])
      check(screen.said.pending === false, 'what the host says of another effect draws the page again')
      w.wake(['save'])
      check(screen.said.pending === true, 'the page does not read that the effect waits')
      check(w.q('save', []) && !w.q('save', [1]), 'what the host says of an effect is said of its calls that were given something')
      waits.clear()
      w.wake(['save'])
      check(screen.said.pending === false, 'the page does not read that the effect waits no more')
      const alone = opened(front, {})
      alone.screen(acted(front).module)
      check(alone.q('save', []) === false, 'a host that says nothing of what waits has an effect wait')
    },
  ],
  [
    'a value the host does not take is not set, and the page is not drawn with it',
    (front) => {
      const sets = []
      const w = opened(front, { set: (name, value) => (sets.push([name, value]), value !== 'too much') })
      w.screen(acted(front).module)
      w.s('text', 'some')
      check(w.e.text === 'some', 'a value the host takes is not set')
      w.s('text', 'too much')
      check(sets.length === 2, 'the host is not asked')
      check(w.e.text === 'some', `a value the host does not take is set: ${w.e.text}`)
      // A host that answers nothing took the value.
      const other = opened(front, { set() {} })
      other.screen(acted(front).module)
      other.s('text', 'taken')
      check(other.e.text === 'taken', 'a value is not set where the host answers nothing')
    },
  ],
  [
    'the host is told the input a call was typed into, and none of a call that was not typed',
    async (front) => {
      const screen = acted(front)
      const fields = []
      const w = opened(front, { call: (name, args, field) => (fields.push(field), new Promise(() => {})) })
      w.screen(screen.module)
      w.c('save', [1], screen.parts.field, true)
      w.c('save', [2], screen.parts.field)
      click(screen.parts.button)
      await settled()
      check(fields.length === 3, `${fields.length} calls were made`)
      check(fields[0] === screen.parts.field, 'the input a call was typed into is not told')
      check(fields[1] === null && fields[2] === null, 'a call that was not typed is told an input')
    },
  ],
  [
    'the window says over its page what its host gives it to say',
    (front) => {
      const says = document.createElement('p')
      const w = opened(front, {}, says)
      w.say('the server is away')
      check(says.textContent === 'the server is away' && says.parentNode === document.body, `the window says ${says.textContent}`)
      w.say('')
      check(says.textContent === '', 'the window goes on saying it')
      const said = []
      const other = opened(front, { say: (text) => said.push(text) })
      other.say('to the host')
      check(said.join() === 'to the host', 'a window with no element to say in does not give it to its host')
    },
  ],
  [
    'a call on its way and why a call was refused stay through a screen the window goes to, and what the window said does not',
    async (front, kinds) => {
      const screen = acted(front)
      const told = hosted()
      const says = document.createElement('p')
      const w = opened(front, told.host, says)
      w.screen(screen.module)
      click(screen.parts.button)
      await settled()
      told.calls[0].answer({ refused: 'no room' })
      await settled()
      click(screen.parts.send)
      await settled()
      // The window goes to a screen that reads the same effect: the call is on its way there, and why the one
      // before it was refused is said there.
      const next = acted(front)
      w.screen(next.module, [], {}, true)
      check(next.said.pending === true, 'a call on its way is not one at the next screen')
      check(w.f('save', [1]) instanceof kinds.Some, 'why a call was refused is not said at the next screen')
      // Its answer is taken there, and the form it was sent from, which is gone, is not put back.
      told.calls[1].answer()
      await settled()
      check(next.said.pending === false, 'the answer to a call made at the screen before is not taken')
      check(screen.said.resets === 0 && next.said.resets === 0, 'a form of the screen before was put back')
      // What the window said over the page is said no more at a screen it comes to, and stays at one it is only
      // sent again.
      w.say('said before')
      w.screen(acted(front).module)
      check(says.textContent === 'said before', 'what the window said goes at a screen it did not come to')
      w.screen(acted(front).module, [], {}, true)
      check(says.textContent === '', 'what the window said stays at a screen it came to')
    },
  ],
  [
    'what a hole shows is written by the page, whatever its kind, and not left to the engine',
    (front, { Money }, { priced }) => {
      const price = new Money(1250, 'EUR')
      for (const [text, shown] of [
        ['9007199254740993', front.S(9007199254740993n)],
        ['EUR 12.50', front.S(price, priced)],
        ['EUR 12.50', front.G(price, 0, priced)],
      ])
        check(text === shown, `${text} is shown as ${shown}`)
    },
  ],
  [
    'what the page works out is its own, and the engine is not asked for it',
    async (front, _, { N, add }) => {
      const screen = asking(front, { say: (w) => `${front.V(w, () => add(N(w.e, 'n'), 1), 16, 0)}` })
      const w = opened(front, {})
      w.screen(screen.module, [], { n: 1 })
      check(screen.text() === '2', `the page shows ${screen.text()}`)
      w.take({ n: 41 })
      check(screen.text() === '42', `the page then shows ${screen.text()}`)
      // A name that is not there yet is one the engine would not find either.
      w.show({})
      await settled()
      check(screen.text() === '42', 'what reads a name that is gone does not keep what it showed')
      check(screen.came.length === 0, 'the engine was asked for')
    },
  ],
  [
    'what the page does not work out is asked of the engine once it came, and keeps what it showed until then',
    async (front, _, { N, add }) => {
      const most = Number.MAX_SAFE_INTEGER
      const say = (w) => `${front.V(w, () => add(N(w.e, 'n'), 1), 16, 7)}`
      const screen = asking(front, { say, answer: (at, w) => `9007199254740992 at ${at}` })
      const w = opened(front, {})
      w.screen(screen.module, [], { n: 1 })
      w.take({ n: most })
      check(screen.text() === '2', `the page shows ${screen.text()} while the engine is on its way`)
      // It is fetched once, however many times it is asked for before it is there.
      w.take({ n: most - 1 })
      w.take({ n: most })
      check(screen.came.length === 1, `the engine was asked for ${screen.came.length} times`)
      screen.came[0].come()
      await settled()
      check(screen.calls.join(' ') === 'what it gives 7', `the engine was asked ${screen.calls.join(' ')}`)
      check(screen.text() === '9007199254740992 at 7', `the page shows ${screen.text()} once the engine came`)
      // What the page works out is its own again.
      w.take({ n: 5 })
      check(screen.text() === '6' && screen.calls.length === 2, 'the engine is asked what the page works out')
      // And it is there from then on.
      w.take({ n: most })
      check(screen.text() === '9007199254740992 at 7' && screen.came.length === 1, 'the engine is fetched again')
    },
  ],
  [
    'what would take more steps than the page works out at one time is asked of the engine',
    async (front) => {
      let worked = 0
      const say = (w) => front.V(w, () => `worked out ${++worked}`, w.e.n, 0)
      const screen = asking(front, { say, answer: () => 'asked' })
      const w = opened(front, {})
      w.screen(screen.module, [], { n: 9_000_000 })
      // The steps are those of one paint: the next has them all again.
      w.take({ n: 9_000_001 })
      check(screen.text() === 'worked out 2' && screen.came.length === 0, `the page shows ${screen.text()}`)
      w.take({ n: 10_000_001 })
      check(worked === 2 && screen.came.length === 1, 'what takes too many steps is worked out')
      screen.came[0].come()
      await settled()
      check(screen.text() === 'asked', `the page shows ${screen.text()}`)
    },
  ],
  [
    'what is not compiled is the engine\'s alone, given what is bound around it',
    async (front) => {
      const screen = asking(front, { say: (w) => front.V(w, 0, 0, 3, w.e.n, 'a row'), answer: (at, ...bound) => bound.slice(0, 2).join(' and ') })
      const w = opened(front, {})
      w.screen(screen.module, [], { n: 1 })
      check(screen.came.length === 1, 'the engine is not asked for as the screen is drawn')
      screen.came[0].come()
      await settled()
      check(screen.text() === '1 and a row', `the page shows ${screen.text()}`)
      // What is bound around it may not be there yet, and the engine is not asked about that.
      const { length } = screen.calls
      w.show({})
      check(screen.text() === '1 and a row' && screen.calls.length === length, 'the engine is given what is not there')
    },
  ],
  [
    'what stops in the engine keeps what it showed, and the page goes on',
    async (front) => {
      const answer = (at, n) => (n === 0 ? { stop: 'division by zero' } : `${12 / n}`)
      const told = hosted()
      const screen = asking(front, { say: (w) => front.V(w, 0, 0, 0, w.e.n), give: (w) => front.V(w, 0, 0, 1, w.e.n), answer })
      const w = opened(front, told.host)
      w.screen(screen.module, [], { n: 3 })
      screen.came[0].come()
      await settled()
      check(screen.text() === '4', `the page shows ${screen.text()}`)
      w.take({ n: 0 })
      check(screen.text() === '4', `the page shows ${screen.text()} of what stopped`)
      // A call given what stopped is not made, then or later.
      click(screen.parts.button)
      await settled()
      check(told.calls.length === 0, 'a call is made with what stopped')
      w.take({ n: 4 })
      check(screen.text() === '3', `the page then shows ${screen.text()}`)
      click(screen.parts.button)
      await settled()
      check(told.calls.length === 1 && told.calls[0].args.join() === '3', 'a call is not made after one that stopped')
    },
  ],
  [
    'a condition the engine works out gives what it bound, and one the page works out binds its own',
    async (front) => {
      let found = null
      const own = (w) => (w.e.n > 1 ? ((found = `own ${w.e.n}`), true) : front.K({}))
      const say = (w) => (front.W(w, (b) => ([found] = b), () => own(w), 8, 0, w.e.n) ? `found ${found}` : 'nothing')
      const answer = (at, n) => (n === 1 ? { value: true, binds: ['by the engine'] } : { value: false })
      const screen = asking(front, { say, answer })
      const w = opened(front, {})
      w.screen(screen.module, [], { n: 1 })
      screen.came[0].come()
      await settled()
      check(screen.text() === 'found by the engine', `the page shows ${screen.text()}`)
      w.take({ n: 2 })
      check(screen.text() === 'found own 2', `the page shows ${screen.text()} of what it works out`)
      w.take({ n: 0 })
      check(screen.text() === 'nothing', `the page shows ${screen.text()} of what does not hold`)
    },
  ],
  [
    'what a person did that asks the engine is done once the engine is there, and once',
    async (front) => {
      const told = hosted()
      const screen = asking(front, { say: () => 'still', give: (w) => front.V(w, 0, 0, 2), answer: () => 'worked out' })
      const w = opened(front, told.host)
      w.screen(screen.module, [], {})
      check(screen.came.length === 0, 'the engine is asked for before anything asks it')
      click(screen.parts.button)
      await settled()
      check(told.calls.length === 0 && screen.came.length === 1, 'the call is made before what it is given is there')
      screen.came[0].come()
      await settled()
      check(told.calls.length === 1, `the call is made ${told.calls.length} times once the engine came`)
      check(told.calls[0].args.join() === 'worked out', `the call is given ${told.calls[0].args.join()}`)
      check(w.q('save', []), 'the page does not say that the call is on its way')
      // One done at a screen that is gone is done no more, whatever the engine is asked there.
      const left = asking(front, { say: () => 'still', give: (w) => front.V(w, 0, 0, 2) })
      w.screen(left.module, [], {})
      click(left.parts.button)
      const next = asking(front, { say: (w) => front.V(w, 0, 0, 0) })
      w.screen(next.module, [], {})
      next.came[0].come()
      await settled()
      left.came[0].come()
      await settled()
      check(told.calls.length === 1, 'a call is made from a screen that is gone')
    },
  ],
  [
    'what a person did that asks an engine that does not come is said not to be done, and is done the next time',
    async (front) => {
      const told = hosted()
      const says = document.createElement('p')
      const screen = asking(front, { say: () => 'still', give: (w) => front.V(w, 0, 0, 2), answer: () => 'worked out' })
      const w = opened(front, told.host, says)
      w.screen(screen.module, [], {})
      click(screen.parts.button)
      await quiet(async () => {
        screen.came[0].fail(new Error('no network'))
        await settled()
      })
      check(says.textContent === 'the sentence of unavailable', `the window says ${says.textContent || 'nothing'}`)
      check(screen.came.length === 1 && told.calls.length === 0, 'the engine is asked for again by itself')
      click(screen.parts.button)
      screen.came[1].come()
      await settled()
      check(told.calls.length === 1 && says.textContent === '', 'the call is not made once the engine came')
      // Of a screen that is gone nothing is said.
      const left = asking(front, { say: () => 'still', give: (w) => front.V(w, 0, 0, 2) })
      w.screen(left.module, [], {})
      click(left.parts.button)
      w.screen(asking(front, { say: () => 'another' }).module, [], {})
      await quiet(async () => {
        left.came[0].fail(new Error('no network'))
        await settled()
      })
      check(says.textContent === '', `the window says ${says.textContent} of a screen that is gone`)
    },
  ],
  [
    'an engine that does not come is asked for again, and is that of the screen it came for',
    async (front) => {
      const screen = asking(front, { say: (w) => front.V(w, 0, 0, 0, w.e.n), answer: (at, n) => `engine ${n}` })
      const w = opened(front, {})
      w.screen(screen.module, [], { n: 1 })
      const said = await quiet(async () => {
        screen.came[0].fail(new Error('no network'))
        await settled()
      })
      check(said.join() === 'no network', `the page says ${said.join() || 'nothing'} of an engine that did not come`)
      check(screen.came.length === 1, 'an engine that did not come is asked for with nothing to work out')
      w.take({ n: 2 })
      check(screen.came.length === 2, 'an engine that did not come is not asked for again')
      // The window went to another screen meanwhile: what the first gives the engine is not what this one asks.
      const next = asking(front, { say: (w) => front.V(w, 0, 0, 0, w.e.n), answer: (at, n) => `next ${n}` })
      w.screen(next.module, [], { n: 3 })
      screen.came[1].come()
      await settled()
      check(screen.calls.join() === 'what it gives', 'the engine is asked for a screen that is gone')
      check(next.came.length === 1 && next.calls.length === 0, 'a screen asks with what another gave')
      next.came[0].come()
      await settled()
      check(next.text() === 'next 3', `the page shows ${next.text()}`)
      // And one that fails once the window left says it, and is no more of the screen it left for.
      const last = asking(front, { say: (w) => front.V(w, 0, 0, 0, w.e.n) })
      w.screen(last.module, [], { n: 4 })
      w.screen(next.module, [], { n: 5 })
      await quiet(async () => {
        last.came[0].fail(new Error('too late'))
        await settled()
      })
      w.take({ n: 5.5 })
      check(next.came.length === 2, 'the engine of a screen is asked for again when that of another did not come')
      next.came[1].come()
      await settled()
      check(next.text() === 'next 5.5', `the page then shows ${next.text()}`)
    },
  ],
  [
    'a value the window keeps that the engine works out starts once the engine is there, and those after it too',
    async (front, _, { N, add }) => {
      const sets = []
      const starts = { kept: (e, w) => front.V(w, 0, 0, 0), next: (e, w) => front.V(w, () => add(N(e, 'kept'), 1), 16, 1) }
      const say = (w) => `${N(w.e, 'kept')} and ${N(w.e, 'next')}`
      const screen = asking(front, { say, starts, reads: ['=kept', '=next'], answer: () => ({ value: 6 }) })
      const w = opened(front, { set: (name, value) => sets.push([name, value]) })
      w.screen(screen.module, [], {})
      check(!('kept' in w.e) && !('next' in w.e), 'a value is there before it started')
      screen.came[0].come()
      await settled()
      check(screen.text() === '6 and 7', `the page shows ${screen.text()}`)
      check(sets.length === 0, 'the host is told of a value that started')
      // It started: what it is given then stays, and it does not start again.
      w.s('kept', 1)
      check(screen.text() === '1 and 7', `the page shows ${screen.text()} of a value given another`)
      w.d(-1)
      check(screen.text() === '1 and 7', 'a value that started starts again')
      // One whose start stops in the engine is not there, and does not hold what starts after it.
      const answer = (at) => (at === 0 ? { stop: 'division by zero' } : { value: 2 })
      const stopped = asking(front, { say: () => 'drawn', starts: { ...starts, next: (e, w) => front.V(w, 0, 0, 1) }, reads: ['=kept', '=next'], answer })
      w.screen(stopped.module, [], {})
      stopped.came[0].come()
      await settled()
      check(!('kept' in w.e) && w.e.next === 2, 'a start that stops stops those after it')
      // One that reads what the window is given later starts then, and what reads it is drawn.
      const later = screened(['=n', '=kept'], [], { kept: (e) => add(N(e, 'n'), 1) })
      w.screen(later.module, [], {})
      later.drawn.length = 0
      w.take({ n: 1 })
      check(w.e.kept === 2 && later.drawn.join() === '6', `it starts as ${w.e.kept}, and the page is told ${later.drawn.join()}`)
    },
  ],
]

// The things, run one after the other: how many there are, and those that are not held, each with why.
export async function kept(front, kinds, values) {
  const title = document.title
  const failed = []
  for (const [what, holds] of things) {
    try {
      await holds(front, kinds, values)
    } catch (stop) {
      failed.push(`${what}: ${stop instanceof Error ? stop.message : stop}`)
    }
    for (const el of put.splice(0)) el.remove()
    document.title = title
  }
  return { things: things.length, failed }
}
