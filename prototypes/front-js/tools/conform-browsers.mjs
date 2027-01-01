// The calls of the conformance record made in each browser: the pures the prototype wrote as JavaScript give the
// bytes of the record in V8, in SpiderMonkey and in JavaScriptCore, or the three engines do not agree.
//
//   node tools/conform-browsers.mjs <the calls, as tools/conform.mjs wrote them> [chromium] [firefox] [webkit]
//
// The page tools/conform.html is served with the runtime, and runs tools/conform-run.js. It ends with 1 when a
// browser gives another value than the record's, fails otherwise, or counts other than the first browser did.
import { readFileSync } from 'node:fs'
import { createServer } from 'node:http'
import path from 'node:path'
import { loadBrowser } from '../../../scripts/lib/dev.ts'

const [calls, ...names] = process.argv.slice(2)
const here = path.join(import.meta.dirname, '..')
const kinds = { '.html': 'text/html; charset=utf-8', '.js': 'text/javascript; charset=utf-8', '.json': 'application/json' }
const server = createServer((req, res) => {
  const at = new URL(req.url, 'http://x').pathname
  // The calls, and the files of tools/ and runtime/, which are all the page reads.
  const file = at === '/calls.json' ? calls : /^\/(tools|runtime)\/[\w.-]+$/.test(at) ? path.join(here, at) : undefined
  try {
    if (!file) throw new Error('not served')
    const body = readFileSync(file)
    res.writeHead(200, { 'content-type': kinds[path.extname(file)] ?? 'application/octet-stream' }).end(body)
  } catch {
    res.writeHead(404).end()
  }
})
await new Promise((up) => server.listen(0, '127.0.0.1', up))
const address = `http://127.0.0.1:${server.address().port}/tools/conform.html`

let wrong = 0
let first
for (const name of names.length ? names : ['chromium']) {
  process.env.BROWSER = name
  const browser = await (await loadBrowser()).launch()
  const page = await browser.newPage()
  await page.goto(address)
  await page.waitForFunction(() => window.ran !== undefined, undefined, { timeout: 300_000 })
  const ran = await page.evaluate(() => window.ran)
  const version = browser.version()
  await browser.close()
  if (ran.failed) {
    wrong += 1
    console.log(`${name} ${version}: the page failed: ${ran.failed}`)
    continue
  }
  console.log(`${name} ${version}: ${ran.written} pures written as JavaScript, ${ran.ofWritten} calls: ${ran.same} gave the bytes of the record, ${ran.engine} said they need the engine (${ran.stops} where the evaluator stops), ${ran.different.length} gave another value, ${ran.crashed.length} failed otherwise`)
  for (const one of [...ran.different, ...ran.crashed].slice(0, 40)) console.log(`    ${one}`)
  wrong += ran.different.length + ran.crashed.length
  // Each browser ends each call as the first did: the same calls give bytes, and the same ask for the engine.
  const counts = JSON.stringify([ran.written, ran.ofWritten, ran.same, ran.engine, ran.stops, ran.asRan])
  first ??= counts
  if (counts !== first) {
    wrong += 1
    console.log(`    ${name} counts other than the first browser: ${counts}, and the first ${first}`)
  }
}
server.close()
process.exit(wrong ? 1 : 0)
