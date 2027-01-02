// Mistakes made on purpose in what asks the engine of a page (crates/skelpy-front/js/engine.js), for what it is to
// do (docs/design/compiled.md, "The engine as a reserve"). `scripts/compiled.ts` makes each in a copy of what
// `skelpy-compiled` wrote and asks the engine again (`asked.js`): a call must be said apart, or what is asked holds
// that no more.
//
// Each is a text of `engine.js` and what takes its place. A text that is not there exactly once is said too, so
// what is written again keeps its mistake.
export const mistakes = [
  { what: 'the steps the engine took are not counted', from: '    rest(spent)\n', to: '' },
  {
    what: 'the engine is given every step, whatever the page has left',
    from: 'give(bound), rest(0))',
    to: 'give(bound), 10_000_000)',
  },
  {
    what: 'no name of the window is told',
    from: '      engine.set(held.id, give(value === undefined ? [name] : [name, value]))\n',
    to: '',
  },
  {
    what: 'a name is told once and never again',
    from: 'if (held.told.get(name) === value) continue',
    to: 'if (held.told.has(name)) continue',
  },
  {
    what: 'a name the window holds no more is told as one that holds nothing',
    from: 'value === undefined ? [name] : [name, value]',
    to: '[name, value ?? null]',
  },
  {
    what: 'what a window was told is kept when the engine is given another screen',
    from: '    held.told.clear()\n',
    to: '',
  },
  {
    what: 'the names the engine held of a window are kept when it is given another screen',
    from: '    engine.clear(held.id)\n',
    to: '',
  },
  {
    what: 'only the names a window was opened with are read',
    from: 'name in w.r ? w.r[name] : w.e[name]',
    to: 'w.e[name]',
  },
  {
    what: 'only the names of the screen a window shows are read',
    from: 'name in w.r ? w.r[name] : w.e[name]',
    to: 'w.r[name]',
  },
  { what: 'what a condition bound is not given', from: 'ask.b = binds || []', to: 'ask.b = []' },
  { what: 'why an expression stopped is not given', from: 'ask.s = stopped', to: 'ask.s = null' },
  {
    what: 'no call of an effect is on its way',
    from: 'if (what === 0) return asking.q(of, first) ? 1 : 0',
    to: 'if (what === 0) return 0',
  },
  {
    what: 'a call is on its way whatever it was given first',
    from: 'if (what === 0) return asking.q(of, first) ? 1 : 0',
    to: 'if (what === 0) return asking.q(of, [1]) ? 1 : 0',
  },
  {
    what: 'no call of an effect was refused',
    from: 'if (what === 1) return give(asking.f(of, first))',
    to: 'if (what === 1) return give(null)',
  },
  {
    what: 'a window that lost its server does not say so',
    from: 'if (what === 2) return asking.o && asking.o() ? 1 : 0',
    to: 'if (what === 2) return 0',
  },
  {
    what: 'no person was forgotten',
    from: 'return asking.n && asking.n(of) ? 1 : 0',
    to: 'return 0',
  },
  {
    what: 'the values of the names bound around an expression are given in the other order',
    from: 'give(bound), rest(0)',
    to: 'give(bound.toReversed()), rest(0)',
  },
  {
    what: 'an expression is asked of the screen the engine was given first',
    from: 'engine.ask_of(held.id, at, expr,',
    to: 'engine.ask_of(held.id, 0, expr,',
  },
]
