// The codec read against the recorded values of the conformance suite: each is read and written back to the same bytes.
import { readFileSync } from 'node:fs'
import { decode, encode, hex, unhex } from '../runtime/codec.js'

const spec = JSON.parse(readFileSync(new URL('../../../conformance/spec/values.json', import.meta.url), 'utf8'))
let wrong = 0
let read = 0
for (const one of spec.values) {
  try {
    const back = hex(encode(decode(unhex(one.hex))))
    read += 1
    if (back !== one.hex) {
      wrong += 1
      console.log(`WRONG ${one.text}: ${one.hex} written back as ${back}`)
    }
  } catch (err) {
    wrong += 1
    console.log(`WRONG ${one.text}: ${err.message}`)
  }
}
console.log(`${read} values read and written back, ${wrong} wrong; other parts of the record: ${Object.keys(spec).filter((key) => key !== 'values')}`)
process.exit(wrong ? 1 : 0)
