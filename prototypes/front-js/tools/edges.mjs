// The calls of the pures of tools/edges/edges.sky, on the values where JavaScript and the evaluator could part:
//
//   node tools/edges.mjs tools/edges/edges.sky
//
// It writes a line for each call, the name of the pure and each argument as its bytes in hex, with tabs between,
// which tools/pures gives the evaluator to write a record of them as conformance/spec/eval.jsonl is written.
import { readFileSync } from 'node:fs'
import { encode, hex } from '../runtime/codec.js'

const P = 2n ** 53n
const POOLS = {
  // Zero and what is near it, what divides with something left over, the ends of 32 bits, the roots of 2^53 and of
  // 2^63, where a product first leaves them, both sides of 2^53, and the ends of 64 bits.
  Int: [0n, 1n, -1n, 2n, -2n, 3n, -3n, 7n, -7n, 10n, 12n, 40n, -41n, 100n, 2n ** 31n - 1n, 2n ** 31n, -(2n ** 31n), 2n ** 32n + 1n, 94906265n, 94906267n, -94906266n, 3037000499n, P - 2n, P - 1n, P, P + 1n, -(P - 1n), -P, -(P + 1n), 2n ** 63n - 1n, -(2n ** 63n)],
  // Nothing, one letter and two, a letter of two bytes and the same in two characters, a character of two units of
  // UTF-16 beside those just under it, which the two orders put apart, and what a screen tests an address for.
  Text: ['', 'a', 'b', 'ab', 'aa', 'A', 'é', 'e\u0301', 'ß', 'z', '😀', 'a😀', '\uffe0', '\ue000', '\ufffd', '𐀀', '@', 'a@b', ' ', '\n', '0', '10', '9', '{n}'],
  Bool: [true, false],
}
// A whole number as a compiled screen holds it: a number while JavaScript holds it exactly.
const held = (v) => (typeof v === 'bigint' && v >= -(P - 1n) && v <= P - 1n ? Number(v) : v)

for (const [, name, params] of readFileSync(process.argv[2], 'utf8').matchAll(/^pure (\w+)\(([^)]*)\)/gm)) {
  const kinds = params.split(',').map((one) => one.split(':')[1]?.trim()).filter(Boolean)
  let calls = [[]]
  for (const kind of kinds) {
    const pool = POOLS[kind] ?? (() => { throw new Error(`${name} takes a ${kind}, which has no values here`) })()
    calls = calls.flatMap((before) => pool.map((value) => [...before, value]))
  }
  for (const args of calls) console.log([name, ...args.map((arg) => hex(encode(held(arg))))].join('\t'))
}
