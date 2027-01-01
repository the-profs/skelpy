// The prototype of the compiler of a screen: what `skelpy build` writes of a screen for a window today, its nodes
// and the pures it runs (dist/screens/<Screen>.bin), written as a module of JavaScript made for that screen alone.
// The fixed parts of the screen are HTML, copied at once; each part that changes is a line that says which names it
// reads and what it sets; and the expressions are JavaScript where JavaScript gives, by construction, what the engine
// gives (runtime/values.js). What is not on that list is not guessed at: the screen is said to need the engine, with
// the expression and the reason, and that is counted.
//
//   node tools/compile.mjs <Screen.bin> <Screen.skyview> <runtime folder, as the module imports it> > Screen.js
//
// A prototype: it reads the values a screen starts with from the `local` lines of its file, where a build has them
// already, and gives a screen thirty names at most.
import { readFileSync } from 'node:fs'
import { decode } from '../runtime/codec.js'

export class Unsupported extends Error {}
const no = (why) => {
  throw new Unsupported(why)
}

const VOID = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'source', 'track', 'wbr'])
const ADDRESSES = new Set(['href', 'xlink:href', 'src', 'action', 'formaction', 'poster', 'cite', 'srcset'])
// Where the parser of HTML keeps no text of spaces, or moves it, so a text that changes has no node to be set in.
const NO_TEXT = new Set(['table', 'thead', 'tbody', 'tfoot', 'tr', 'colgroup', 'select', 'optgroup'])
const FOREIGN = new Set(['svg', 'math'])
const BINOPS = { '+': 'add', '-': 'sub', '*': 'mul', '/': 'div', '%': 'rem', '==': 'eq', '!=': 'ne', '<': 'lt', '<=': 'le', '>': 'gt', '>=': 'ge' }

const ident = (name) => /^[A-Za-z_$][\w$]*$/.test(name)
const member = (object, name) => (ident(name) ? `${object}.${name}` : `${object}[${JSON.stringify(name)}]`)
const text = (s) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
const quoted = (s) => s.replace(/&/g, '&amp;').replace(/"/g, '&quot;')

// The values a screen starts with: the `local` lines of its file whose value is written out, a number, a text, true,
// false, or none. A build knows each from the program; the prototype reads the file.
export function locals(source) {
  const setup = /<skelpy\b[^>]*>([\s\S]*?)<\/skelpy>/.exec(source)?.[1] ?? ''
  const found = {}
  for (const line of setup.split('\n')) {
    const said = /^\s*local\s+([A-Za-z_]\w*)\s*(?::[^=]+)?=\s*(.+?)\s*$/.exec(line)
    if (!said) continue
    const [, name, value] = said
    if (/^-?\d+$/.test(value) && Number.isSafeInteger(Number(value))) found[name] = value
    else if (/^"(?:[^"\\{]|\\.)*"$/.test(value)) found[name] = JSON.stringify(JSON.parse(value))
    else if (value === 'true' || value === 'false') found[name] = value
    else if (value === 'none') found[name] = 'null'
    else found[name] = undefined
  }
  return found
}

// With `survey`, nothing stops at what needs the engine: each expression and each part of the page that does is counted
// with its reason, and the module is not written.
export function compile(payload, starts, runtime = '.', survey = false) {
  const used = new Map([['front', new Set(['T'])], ['values', new Set()], ['kinds', new Set()]])
  const use = (file, name) => (used.get(file).add(name), name)
  const bits = new Map()
  const bitOf = (name) => {
    if (!bits.has(name)) {
      if (bits.size >= 30) lack('more names than the prototype gives a screen')
      bits.set(name, 2 << bits.size)
    }
    return bits.get(name)
  }
  const templates = []
  // The effects whose refusal the screen says itself: whether it reads the `err` the effect gives, and no text.
  const refusals = new Map()
  const pures = new Map()
  const pureCode = []
  let title = 0
  let serial = 0
  const fresh = (letter) => `${letter}${serial++}`
  // What was counted: each expression of the screen, those the engine is needed for, with the reason, and the parts
  // of the page that are no expression and that the prototype does not draw.
  const counted = { expressions: 0, engine: [], parts: [] }
  // A part of the page the prototype does not draw: said once, and the survey goes on.
  const lack = (why) => {
    if (!survey) no(why)
    if (!counted.parts.includes(why)) counted.parts.push(why)
    return undefined
  }

  // An expression as JavaScript. `scope` is the names bound around it, the innermost last, each with the variable
  // that holds it and how deep its block is; `deps`, when the expression is of a part that is drawn, takes the names
  // it reads: the bits of those of the window, and the depths of those bound around it. What `is` binds is added to
  // `binds`, for what is read where it holds.
  function ex(x, scope, deps, binds) {
    const sub = (y, within = scope) => ex(y, within, deps, undefined)
    switch (x.k) {
      case 'int':
        return typeof x.n === 'number' ? String(x.n) : no('a number past 2^53 written in the screen')
      case 'text':
        return JSON.stringify(x.s)
      case 'bool':
        return String(x.v)
      case 'none':
        return 'null'
      case 'name': {
        for (let at = scope.length - 1; at >= 0; at--) {
          if (scope[at].name !== x.n) continue
          // What a function is given is read by nothing outside it.
          if (!scope[at].given) deps?.depths.add(scope[at].depth)
          return scope[at].js
        }
        if (deps) deps.bits |= bitOf(x.n)
        reading?.add(x.n)
        return member('e', x.n)
      }
      case 'field': {
        if (x.maybe) no('a field of a value that may be none')
        if (/^\d+$/.test(x.name)) return `${use('values', 'place')}(${sub(x.a)}, ${Number(x.name)})`
        return `${use('values', 'field')}(${sub(x.a)}, ${JSON.stringify(x.name)})`
      }
      case 'interp': {
        const parts = x.parts.map((part) => (part.k === 'lit' ? JSON.stringify(part.s) : `${use('values', 'H')}(${sub(part.e)})`))
        // A text made of parts is bounded as any text is; one that is written out whole is as long as it is written.
        return x.parts.every((part) => part.k === 'lit') ? `(${parts.join(' + ') || '""'})` : `${use('values', 'made')}(${parts.join(' + ')})`
      }
      case 'unop':
        if (x.op === 'not') return `${use('values', 'not')}(${sub(x.a)})`
        if (x.op === 'neg') return `${use('values', 'neg')}(${sub(x.a)})`
        return no(`the operator ${x.op}`)
      case 'binop': {
        if (x.op === 'and' || x.op === 'or') {
          // What the first of an `and` binds holds in the second.
          const bound = []
          const a = ex(x.a, scope, deps, x.op === 'and' ? bound : undefined)
          const b = ex(x.b, [...scope, ...bound], deps, x.op === 'and' ? bound : undefined)
          binds?.push(...bound)
          const B = use('values', 'B')
          return `(${B}(${a}) ${x.op === 'and' ? '&&' : '||'} ${B}(${b}))`
        }
        const op = BINOPS[x.op] ?? no(`the operator ${x.op}`)
        return `${use('values', op)}(${sub(x.a)}, ${sub(x.b)})`
      }
      case 'is': {
        const a = sub(x.a)
        if (x.pat === 'none') return `(${a} === null)`
        const kind = { some: 'Some', ok: 'Ok', err: 'Err' }[x.pat]
        if (x.pat === 'held') {
          if (!x.name) return no('a shape asked of a value')
          const held = declare(fresh('x'))
          binds?.push({ name: x.name, js: held, depth: depthOf(scope) })
          return `(${held} = ${a}, true)`
        }
        if (!kind) return no(`a value asked whether it is the tag ${x.name}`)
        use('kinds', kind)
        if (!x.name || !binds) return `(${a} instanceof ${kind})`
        const [seen, held] = [declare(fresh('x')), declare(fresh('x'))]
        binds.push({ name: x.name, js: held, depth: depthOf(scope) })
        return `((${seen} = ${a}) instanceof ${kind} && (${held} = ${seen}.value, true))`
      }
      case 'if': {
        const bound = []
        const cond = ex(x.cond, scope, deps, bound)
        return `(${use('values', 'B')}(${cond}) ? ${sub(x.then, [...scope, ...bound])} : ${sub(x.else)})`
      }
      case 'some':
      case 'ok':
      case 'err': {
        const kind = use('kinds', { some: 'Some', ok: 'Ok', err: 'Err' }[x.k])
        return `new ${kind}(${sub(x.value)})`
      }
      case 'list':
        return `[${x.xs.map((one) => sub(one)).join(', ')}]`
      case 'tuple':
        return `new ${use('kinds', 'Tuple')}([${x.xs.map((one) => sub(one)).join(', ')}])`
      case 'range':
        return `${use('values', 'range')}(${sub(x.from)}, ${sub(x.to)})`
      case 'method': {
        const [first] = x.args
        if ((x.name === 'count' || x.name === 'length') && x.args.length === 0 && !x.text) return `${use('values', x.name)}(${sub(x.recv)})`
        if (x.name === 'has' && x.args.length === 1 && !x.text) return `${use('values', 'has')}(${sub(x.recv)}, ${sub(first)})`
        if (x.name === 'contains' && x.args.length === 1 && x.text) return `${use('values', 'contains')}(${sub(x.recv)}, ${sub(first)})`
        if (x.name === 'map' && x.args.length === 1 && first.k === 'function' && first.params.length === 1) {
          // The function is given each value under its name, which what it reads finds before the names around it.
          const given = fresh('g')
          const within = [...scope, { name: first.params[0], js: given, depth: depthOf(scope), given: true }]
          return `${use('values', 'map')}(${sub(x.recv)}, (${given}) => ${sub(first.body, within)})`
        }
        return no(`the method ${x.name}`)
      }
      case 'call': {
        const pure = pureOf(x.name)
        // What the pure reads of the program is read by what calls it.
        for (const name of pure.reads) {
          if (deps) deps.bits |= bitOf(name)
          reading?.add(name)
        }
        return `${pure.js}(${x.args.map((one) => sub(one)).join(', ')})`
      }
      case 'refusal':
      case 'pending': {
        if (x.args.length) return no(`${x.k} of a call by what it was given`)
        if (x.k === 'refusal') refusals.set(x.name, Boolean(x.err))
        if (deps) deps.bits |= bitOf(`${x.k === 'refusal' ? '!' : '?'}${x.name}`)
        return `w.${x.k === 'refusal' ? 'r' : 'n'}(${JSON.stringify(x.name)})`
      }
      default:
        return no(`an expression that is ${x.k}`)
    }
  }
  const depthOf = (scope) => scope.at(-1)?.depth ?? 0

  // The variables a block declares for what its conditions bind: each block sets where they are declared.
  let declared = []
  const declare = (name) => (declared.push(name), name)

  // The names of the program the pure being written reads, when one is.
  let reading
  // A pure as a function of JavaScript, written once, with the names of the program it reads. One that calls itself
  // needs the engine, which counts its steps and how deep its calls go: JavaScript would go on where the engine stops.
  function pureOf(name) {
    if (pures.has(name)) {
      const known = pures.get(name)
      if (known === null) no(`the pure ${name}, which calls itself`)
      return known ?? no(`the pure ${name}, which needs the engine`)
    }
    const pure = payload.pures.find((one) => one.name === name) ?? no(`the pure ${name}, which the screen was not given`)
    const js = `pure${pures.size}_${name.replace(/\W/g, '_')}`
    pures.set(name, null)
    const outer = [declared, reading]
    declared = []
    reading = new Set()
    // The body of a pure is an expression of the screen, counted once.
    counted.expressions += 1
    try {
      const scope = pure.params.map((param, at) => ({ name: param, js: `a${at}`, depth: 0 }))
      const body = ex(pure.body, scope, undefined, undefined)
      const vars = declared.length ? `let ${declared.join(', ')}; ` : ''
      pureCode.push(`function ${js}(${scope.map((one) => one.js).join(', ')}) { ${vars}return ${body} }`)
      pures.set(name, { js, reads: reading })
    } catch (err) {
      pures.set(name, undefined)
      if (err instanceof Unsupported) {
        counted.engine.push(err.message)
        why.set(name, err.message)
      }
      throw err
    } finally {
      ;[declared, reading] = outer
    }
    return pures.get(name)
  }
  const why = new Map()

  // An expression of the screen, counted: written, or the reason the engine is needed for it.
  const tries = []
  function counting(x, write) {
    counted.expressions += 1
    tries.push(x)
    if (!survey) return write()
    try {
      return write()
    } catch (err) {
      if (!(err instanceof Unsupported)) throw err
      counted.engine.push(err.message)
      return 'null'
    }
  }

  // What an element does on an event, as a statement.
  function action(a, scope, form) {
    const value = (x) => counting(x, () => ex(x, scope, undefined, undefined))
    const args = (xs) => `[${xs.map(value).join(', ')}]`
    switch (a.k) {
      case 'assign':
        return `w.s(${JSON.stringify(a.name)}, ${value(a.expr)})`
      case 'call':
        return `w.c(${JSON.stringify(a.name)}, ${args(a.args)}${form ? `, ${form}` : ''})`
      case 'go':
        return `w.g(${JSON.stringify(a.name)}, ${args(a.args)}, ${a.in ? value(a.in) : 'undefined'})`
      case 'back':
        return 'w.b()'
      default:
        return lack(`an action that is ${a.k}`)
    }
  }

  // A block: some nodes drawn together, as a function that makes a fragment. `scope` is the names bound around it,
  // `depth` how many rows and bound values it is inside, `form` the form it is in, and `masks` the bits of the blocks
  // around it, which a heading inside it is named by. It gives the function, and what the block reads.
  function block(nodes, scope, depth, param, form, around) {
    const outer = declared
    declared = []
    const reads = { bits: 0, depths: new Set() }
    const refs = []
    const setup = []
    const updates = []
    let html = ''
    // A part that is drawn again when what it reads changed: the bits it is drawn at, and bit 1 when it reads a row
    // or a bound value, of this block or of one around it.
    const maskOf = (deps) => deps.bits | (deps.depths.size ? 1 : 0)
    const took = (deps) => {
      reads.bits |= deps.bits
      for (const one of deps.depths) reads.depths.add(one)
    }
    const partsOf = (parts, deps) =>
      parts.map((part) => (part.k === 'lit' ? JSON.stringify(part.s) : `${use('values', 'S')}(${counting(part.e, () => ex(part.e, scope, deps, undefined))})`)).join(' + ')

    // The nodes of a parent, written after `html`: `start` is how JavaScript reaches the first of them, and each
    // after it is reached from the one before.
    function children(list, start, parentTag, inForm) {
      let before
      let wasText = false
      const next = () => (before === undefined ? start : `${before}.nextSibling`)
      list.forEach((node) => {
        let path = next()
        let held
        const ref = () => {
          if (!held) {
            held = fresh('n')
            refs.push(`${held} = ${path}`)
          }
          return held
        }
        if (node.k === 'text') {
          const fixed = node.parts.every((part) => part.k === 'lit')
          const said = fixed ? node.parts.map((part) => part.s).join('') : undefined
          // A text of nothing has no node in what the parser reads, and one of spaces has none where the parser keeps
          // none: nothing stands for either.
          if (said === '' || (said !== undefined && NO_TEXT.has(parentTag) && said.trim() === '')) return
          if (NO_TEXT.has(parentTag)) lack(`a text inside <${parentTag}>`)
          // Two texts side by side are one node to the parser: a comment between them keeps them two.
          if (wasText) {
            html += '<!>'
            before = `(${path})`
            path = next()
          }
          wasText = true
          if (fixed) html += text(said)
          else {
            const deps = { bits: 0, depths: new Set() }
            const value = partsOf(node.parts, deps)
            const cache = fresh('c')
            setup.push(`let ${cache}`)
            html += ' '
            took(deps)
            updates.push({ mask: maskOf(deps), code: `(v = ${value}) !== ${cache} && (${ref()}.data = ${cache} = v)` })
          }
          before = held ?? `(${path})`
          return
        }
        wasText = false
        if (node.k === 'el') {
          const el = element(node, ref, inForm)
          const inside = el.refs || node.children.some(needs)
          if (inside) ref()
          children(node.children, `${inside ? held : path}.firstChild`, node.tag, el.form ?? inForm)
          if (!VOID.has(node.tag)) html += `</${node.tag}>`
        } else if (node.k === 'if' || node.k === 'for') {
          html += '<!>'
          const anchor = ref()
          if (node.k === 'if') branch(node, anchor, inForm)
          else rows(node, anchor, inForm)
        } else lack(`a node that is ${node.k}`)
        before = held ?? `(${path})`
      })
    }
    // Whether a node, or one inside it, is reached by the block: all but text and elements that never change.
    const needs = (node) =>
      node.k === 'if' ||
      node.k === 'for' ||
      (node.k === 'text' && node.parts.some((part) => part.k !== 'lit')) ||
      (node.k === 'el' && (node.on.length > 0 || node.model !== null || node.form || node.attrs.some((one) => one.parts.some((part) => part.k !== 'lit')) || node.children.some(needs)))

    function element(node, ref, inForm) {
      if (FOREIGN.has(node.tag)) lack(`<${node.tag}>, which the prototype does not draw`)
      if (node.live) lack('an input that calls as it is typed')
      if (node.scroll) lack('a window of the rows of a flow')
      let needed = false
      html += `<${node.tag}`
      for (const one of node.attrs) {
        if (one.parts.every((part) => part.k === 'lit')) {
          const said = one.parts.map((part) => part.s).join('')
          html += said === '' ? ` ${one.name}` : ` ${one.name}="${quoted(said)}"`
          continue
        }
        if (ADDRESSES.has(one.name.toLowerCase())) lack(`an address that changes, in ${one.name}`)
        needed = true
        const deps = { bits: 0, depths: new Set() }
        const single = one.bound && one.parts.length === 1 && one.parts[0].k === 'expr'
        const value = single ? counting(one.parts[0].e, () => ex(one.parts[0].e, scope, deps, undefined)) : partsOf(one.parts, deps)
        took(deps)
        updates.push({ mask: maskOf(deps), code: `${use('front', 'attr')}(${ref()}, ${JSON.stringify(one.name)}, ${value}, ${use('values', 'S')})` })
      }
      html += '>'
      let formed
      if (node.form) {
        // A form sends one call at a time, and is put back to what it starts with when its call is done.
        needed = true
        formed = fresh('f')
        const back = node.resets.map((one) => `w.s(${JSON.stringify(one.name)}, ${counting(one.init, () => ex(one.init, scope, undefined, undefined))})`)
        setup.push(`const ${formed} = { o: false, r() { ${back.join('; ')} } }`)
      }
      if (node.model) {
        const { name, kind, maybe, fields } = node.model
        if (kind !== 'Text' || maybe || fields) lack(`an input bound to a value that is ${maybe ? 'an Option of ' : ''}${kind}`)
        if (scope.some((one) => one.name === name)) lack('an input bound to a value of a component')
        needed = true
        const input = ref()
        setup.push(`${input}.addEventListener("input", () => w.s(${JSON.stringify(name)}, ${input}.value))`)
        reads.bits |= bitOf(name)
        updates.push({ mask: bitOf(name), code: `(v = ${member('e', name)}) !== ${input}.value && (${input}.value = v)` })
      }
      for (const on of node.on) {
        needed = true
        const acts = action(on.action, scope, on.action.k === 'call' ? (formed ?? inForm) : undefined)
        // An event with `when` does nothing while its condition does not hold, read as the event comes.
        const does = on.when ? `if (${use('values', 'B')}(${counting(on.when, () => ex(on.when, scope, undefined, undefined))})) { ${acts} }` : acts
        if (on.event === 'click') setup.push(`${ref()}.addEventListener("click", (event) => { event.preventDefault(); ${does} })`)
        else if (on.event === 'enter') setup.push(`${ref()}.addEventListener("keydown", (event) => { if (event.key === "Enter" && !event.isComposing && event.keyCode !== 229) { event.preventDefault(); ${does} } })`)
        else if (on.event === 'change' || on.event === 'input' || on.event === 'submit') setup.push(`${ref()}.addEventListener(${JSON.stringify(on.event)}, () => { ${does} })`)
        else lack(`the event ${on.event}`)
      }
      // The tab is named by a <title> the view draws, or by its first heading: by what these read, and the blocks
      // they are in.
      if (node.tag === 'h1' || node.tag === 'title') titled = true
      return { refs: needed, form: formed }
    }
    let titled = false

    // An `if`: the branch that holds is drawn, and what its condition binds is held for it.
    function branch(node, anchor, inForm) {
      const deps = { bits: 0, depths: new Set() }
      const bound = []
      const cond = counting(node.cond, () => ex(node.cond, scope, deps, bound))
      took(deps)
      const inner = depth + (bound.length ? 1 : 0)
      const within = [...scope, ...bound.map((one) => ({ ...one, depth: inner }))]
      const mine = maskOf(deps)
      const [then, other] = [node.then, node.else].map((nodes, at) => (nodes.length ? block(nodes, at === 0 ? within : scope, at === 0 ? inner : depth, undefined, inForm, around | mine) : undefined))
      const [which, drawn] = [fresh('k'), fresh('g')]
      setup.push(`let ${which} = 0, ${drawn}`)
      const inside = [then, other].reduce((mask, one) => mask | (one ? one.mask : 0), 0)
      for (const one of [then, other]) if (one) merge(one)
      const make = (one) => (one ? `(${one.code})()` : 'undefined')
      const put = use('front', 'put')
      const rm = use('front', 'rm')
      // A branch that stays is drawn again where it reads what changed: with what its condition bound, when that changed.
      const stays = `${drawn} && ${drawn}.p(${bound.length ? 'd | 1' : 'd'})`
      const turned = `const k = ${use('values', 'B')}(${cond}) ? 1 : 2; if (k !== ${which}) { ${drawn} && ${rm}(${drawn}); ${drawn} = (${which} = k) === 1 ? ${make(then)} : ${make(other)}; ${drawn} && ${put}(${drawn}, ${anchor}.parentNode, ${anchor}) } else ${stays}`
      // What is inside reads nothing the condition does not: the block is drawn again only when the condition is.
      const code = (inside & ~mine) === 0 && mine !== 0 ? turned : `if (${test(mine)}) { ${turned} } else ${drawn} && ${drawn}.p(d)`
      updates.push({ mask: mine | inside, code, block: true })
    }

    // A `for`: the rows of a flow, or of a list the screen works out, each drawn by its key.
    function rows(node, anchor, inForm) {
      if (node.by) lack('a flow drawn for each row of another')
      const deps = { bits: 0, depths: new Set() }
      const source = node.source ? counting(node.source, () => ex(node.source, scope, deps, undefined)) : ((deps.bits |= bitOf(node.flow)), member('e', node.flow))
      took(deps)
      const item = fresh('r')
      const inner = depth + 1
      const within = [...scope, { name: node.item, js: item, depth: inner, row: !node.source }]
      const one = block(node.children, within, inner, item, inForm, around | maskOf(deps))
      if (!one) return lack('a row that draws nothing')
      merge(one)
      // The key of a row is what its key shows, and of a list without one its place.
      const key = node.key ? `(${item}) => ${use('values', 'keyed')}(${counting(node.key, () => ex(node.key, within, undefined, undefined))})` : '(row, at) => "@" + at'
      const list = fresh('b')
      // What a row reads besides itself: a row that is the one it was is drawn again only at these.
      const rowMask = one.bits | ([...one.depths].some((at) => at < inner) ? 1 : 0)
      setup.push(`const ${list} = ${use('front', 'each')}(${anchor}, ${one.code}, ${key}, ${rowMask})`)
      updates.push({ mask: maskOf(deps) | rowMask, code: `${list}(${use('values', 'list')}(${source}), d)`, block: true })
    }

    // What a block inside this one reads is read by this one: its names, and the rows and bound values around it.
    function merge(one) {
      reads.bits |= one.bits
      for (const at of one.depths) if (at <= depth) reads.depths.add(at)
      if (one.titled) titled = true
    }

    // A block that begins with a block begins with a node that stays, so where it begins is known.
    const root = fresh('r')
    if (nodes[0].k === 'if' || nodes[0].k === 'for') {
      html += '<!>'
      children(nodes, `${root}.firstChild.nextSibling`, '', form)
    } else children(nodes, `${root}.firstChild`, '', form)

    if (html === '') {
      declared = outer
      return undefined
    }
    const template = `t${templates.length}`
    templates.push(html)
    // The bits a heading of this block is named at: what the block reads, and the blocks around it.
    if (titled) title |= reads.bits | around | (reads.depths.size ? 1 : 0)
    const mask = reads.bits | (reads.depths.size ? 1 : 0)
    const lines = []
    lines.push(`const ${root} = ${template}.cloneNode(true)`)
    lines.push(`const a = ${root}.firstChild, b = ${root}.lastChild`)
    if (refs.length) lines.push(`const ${refs.join(', ')}`)
    if (declared.length) lines.push(`let ${declared.join(', ')}`)
    lines.push(...setup)
    const body = updates.map((one) => `if (${test(one.mask)}) ${wrap(one)}`)
    const sets = param ? `${param} = x; ` : ''
    lines.push(`const p = (d${param ? ', x' : ''}) => { ${sets}${updates.some((one) => /\bv\b/.test(one.code)) ? 'let v; ' : ''}${body.join('; ')} }`)
    lines.push(`p(-1${param ? `, ${param}` : ''})`)
    lines.push('return { a, b, p }')
    declared = outer
    return { code: `(${param ?? ''}) => { ${lines.join('; ')} }`, bits: reads.bits, depths: reads.depths, mask, titled }
  }
  const wrap = (one) => (one.block ? `{ ${one.code} }` : one.code)
  // A part is drawn when what it reads changed, and one that reads nothing when its block is made.
  const test = (mask) => (mask ? `d & ${mask}` : 'd === -1')

  // The pures alone, of a program and no screen: each as a function given `e`, the names of the program.
  if (payload.k === 'pures') {
    for (const pure of payload.pures) {
      try {
        pureOf(pure.name)
      } catch (err) {
        if (!(err instanceof Unsupported)) throw err
      }
    }
    const written = [...pures].filter(([, pure]) => pure)
    return { used, code: `${pureCode.join('\n')}\nreturn { ${written.map(([name, pure]) => `${JSON.stringify(name)}: ${pure.js}`).join(', ')} }`, why, counted }
  }
  let made
  try {
    made = block(payload.ui, [], 0, undefined, undefined, 0)
    if (!made) no('a screen that draws nothing')
  } catch (err) {
    if (!(err instanceof Unsupported)) throw err
    return { engine: err.message, at: tries.at(-1), counted }
  }
  if (survey) {
    // The pures the screen was given and did not call where the survey went are read too.
    for (const pure of payload.pures) {
      if (pures.has(pure.name)) continue
      try {
        pureOf(pure.name)
      } catch (err) {
        if (!(err instanceof Unsupported)) throw err
      }
    }
    return { counted }
  }
  // The values the screen starts with, of the names it keeps.
  const keeps = Object.entries(starts).map(([name, value]) => {
    if (value === undefined) lack(`the value ${name} starts with, which the prototype does not read`)
    return `${JSON.stringify(name)}: ${value}`
  })
  const imports = [...used]
    .filter(([, names]) => names.size)
    .map(([file, names]) => `import { ${[...names].sort().join(', ')} } from ${JSON.stringify(`${runtime}/${file}.js`)}`)
  const code = [
    `// ${payload.screen}: written by the prototype of the compiler (prototypes/front-js/tools/compile.mjs) from the screen of the same name.`,
    ...imports,
    ...templates.map((html, at) => `const t${at} = T(${JSON.stringify(html)})`),
    'export default {',
    `  n: { ${[...bits].map(([name, bit]) => `${JSON.stringify(name)}: ${bit}`).join(', ')} },`,
    `  k: { ${keeps.join(', ')} },`,
    `  r: { ${[...refusals].map(([name, err]) => `${JSON.stringify(name)}: ${err}`).join(', ')} },`,
    `  t: ${title},`,
    `  m: (w) => { const e = w.e; ${pureCode.join('; ')}${pureCode.length ? '; ' : ''}return (${made.code})() },`,
    '}',
    '',
  ].join('\n')
  return { code, counted }
}

if (import.meta.url === `file://${process.argv[1]}`) {
  const [bin, view, runtime] = process.argv.slice(2)
  const payload = decode(new Uint8Array(readFileSync(bin)))
  const made = compile(payload, locals(readFileSync(view, 'utf8')), runtime)
  if (made.engine) {
    console.error(`${payload.screen} needs the engine: ${made.engine}`)
    process.exit(1)
  }
  process.stdout.write(made.code)
}
