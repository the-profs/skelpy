// How much of the screens the prototype of the compiler writes as JavaScript, and what needs the engine, with the
// reasons: each screen read whole, past what stops a build of it.
//
//   node tools/cover.mjs <built program> <its source folder> [<built program> <its source folder>...]
//
// A built program is the folder `skelpy build` wrote, which holds screens/<Screen>.bin.
import { readdirSync, readFileSync } from 'node:fs'
import path from 'node:path'
import { decode } from '../runtime/codec.js'
import { compile, locals } from './compile.mjs'

const words = process.argv.slice(2)
const rows = []
const reasons = new Map()
const note = (why, screen) => reasons.set(why, [...(reasons.get(why) ?? []), screen])
for (let at = 0; at < words.length; at += 2) {
  const [built, source] = [words[at], words[at + 1]]
  for (const file of readdirSync(path.join(built, 'screens')).sort()) {
    if (!file.endsWith('.bin')) continue
    const name = file.slice(0, -4)
    const payload = decode(new Uint8Array(readFileSync(path.join(built, 'screens', file))))
    const starts = locals(readFileSync(path.join(source, `${name}.skyview`), 'utf8'))
    const screen = `${path.basename(source)}/${name}`
    const { counted } = compile(payload, starts, '.', true)
    const whole = compile(payload, starts, '.')
    for (const why of counted.engine) note(why, screen)
    for (const why of counted.parts) note(why, screen)
    rows.push({ screen, expressions: counted.expressions, engine: counted.engine.length, parts: counted.parts.length, whole: !whole.engine })
  }
}
const total = rows.reduce((sum, row) => ({ expressions: sum.expressions + row.expressions, engine: sum.engine + row.engine }), { expressions: 0, engine: 0 })
console.log('| Screen | Expressions | Written as JavaScript | Need the engine | Parts of the page not drawn | The screen whole |')
console.log('| --- | ---: | ---: | ---: | ---: | --- |')
for (const row of rows) console.log(`| ${row.screen} | ${row.expressions} | ${row.expressions - row.engine} | ${row.engine} | ${row.parts} | ${row.whole ? 'compiled' : 'needs the engine'} |`)
const share = ((100 * (total.expressions - total.engine)) / total.expressions).toFixed(1)
console.log(`| all ${rows.length} | ${total.expressions} | ${total.expressions - total.engine} (${share}%) | ${total.engine} | | ${rows.filter((row) => row.whole).length} compiled |`)
console.log('\n| What needs the engine | Times | Screens |')
console.log('| --- | ---: | --- |')
for (const [why, screens] of [...reasons].sort((one, other) => other[1].length - one[1].length)) console.log(`| ${why} | ${screens.length} | ${[...new Set(screens)].join(', ')} |`)
