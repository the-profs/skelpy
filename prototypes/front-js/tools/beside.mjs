// A compiled screen beside the window of today, both on one Skelpy server: the same things are done in both, and
// after each the two pages must show the same.
//
//   node tools/beside.mjs <program>:<port of the window of today>:<port of the compiled page>...
//
// The programs are two of examples/ whose screens use what the three of projects/ do not. BROWSER names the browser,
// as for the checks of the repository. It ends with 1 when the two pages of a program show something else.
import { loadBrowser } from '../../../scripts/lib/dev.ts'

// What a page shows: its words, its elements with what they say of themselves, and what its fields hold.
const shown = (page) =>
  page.evaluate(() => {
    const main = document.querySelector('#app main')
    const said = ['aria-pressed', 'aria-label', 'aria-invalid', 'aria-describedby', 'placeholder', 'style']
    const element = (one) => [one.tagName.toLowerCase(), ...one.classList, ...said.filter((name) => one.hasAttribute(name)).map((name) => `${name}=${one.getAttribute(name)}`)].join(' ')
    return JSON.stringify(
      {
        tab: document.title,
        words: main?.innerText.replace(/\s+/g, ' ').trim(),
        elements: [...(main?.querySelectorAll('*') ?? [])].map(element),
        fields: [...(main?.querySelectorAll('input') ?? [])].map((one) => one.value),
      },
      null,
      1,
    )
  })

// What is done in each program: each thing names the pages it is done in, `today`, `compiled` or both, and the words
// both pages show once it is done.
const things = {
  life: [
    { does: 'the board as it starts', until: 'Generation 0' },
    { does: 'a generation passes, asked in the window of today', in: ['today'], act: (page) => page.click('text=Next'), until: 'Generation 1' },
    { does: 'a cell is turned over in the compiled page', in: ['compiled'], act: (page) => page.click('[aria-label="3, 4"]'), until: '6 cells are alive' },
    { does: 'the cell is turned back in the window of today', in: ['today'], act: (page) => page.click('[aria-label="3, 4"]'), until: '5 cells are alive' },
    { does: 'a generation passes, asked in the compiled page', in: ['compiled'], act: (page) => page.click('text=Next'), until: 'Generation 2' },
  ],
  signup: [
    { does: 'the page as it starts', until: '0 joined' },
    { does: 'a text with no @ is typed', in: ['today', 'compiled'], act: (page) => page.fill('input', 'abc'), until: 'An address has an @' },
    { does: 'Enter is pressed on it, and nothing is sent', in: ['today', 'compiled'], act: (page) => page.press('input', 'Enter'), until: '0 joined', wait: 400 },
    { does: 'an address is typed', in: ['today', 'compiled'], act: (page) => page.fill('input', 'a@example.com'), until: '0 joined', without: 'An address has an @' },
    { does: 'Enter is pressed in the compiled page', in: ['compiled'], act: (page) => page.press('input', 'Enter'), until: '1 joined', apart: true },
    { does: 'Enter is pressed in the window of today', in: ['today'], act: (page) => page.press('input', 'Enter'), until: '2 joined' },
  ],
}

const browser = await (await loadBrowser()).launch()
let wrong = 0
for (const word of process.argv.slice(2)) {
  const [program, today, compiled] = word.split(':')
  const pages = {}
  const met = []
  for (const [name, port] of [['today', today], ['compiled', compiled]]) {
    const page = await (await browser.newContext()).newPage()
    page.on('pageerror', (err) => met.push(`${name}: ${err.message}`))
    page.on('console', (line) => line.type() === 'error' && met.push(`${name}: ${line.text()}`))
    await page.goto(`http://127.0.0.1:${port}/`)
    await page.waitForSelector('#app main')
    pages[name] = page
  }
  let done = 0
  for (const thing of things[program]) {
    for (const name of thing.in ?? []) await thing.act(pages[name])
    if (thing.wait) await new Promise((after) => setTimeout(after, thing.wait))
    // Both pages come to the words, and then show the same; a page that called keeps its own fields until the other has.
    const ends = Date.now() + 5000
    let [a, b] = ['', '']
    const there = (text) => text.includes(thing.until) && !(thing.without && text.includes(thing.without))
    for (;;) {
      ;[a, b] = [await shown(pages.today), await shown(pages.compiled)]
      if (there(a) && there(b) && (thing.apart || a === b)) break
      if (Date.now() > ends) break
      await new Promise((after) => setTimeout(after, 50))
    }
    if (there(a) && there(b) && (thing.apart || a === b)) {
      done += 1
      continue
    }
    wrong += 1
    console.log(`FAIL ${program}: ${thing.does}\n--- the window of today\n${a}\n--- the compiled page\n${b}`)
    break
  }
  for (const one of met) console.log(`FAIL ${program}: ${one}`)
  wrong += met.length
  console.log(`${program}: ${done} of ${things[program].length} things done show the same in both pages`)
}
await browser.close()
process.exit(wrong ? 1 : 0)
