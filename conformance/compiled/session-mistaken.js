// One mistake of `session-mistakes.js`, in a process of its own (scripts/sessions.ts starts one for each): what
// `skelpy-compiled sessions` wrote that is the same each time is done again with the session of a folder, which has
// the mistake, and what is written out is why the mistake is not told, or nothing where it is told.
// A process of its own is what can be stopped whatever the mistake does to the session: one can leave it going round
// for ever, which the script that started this ends after a time, and one can have it hold more with each round,
// which a thread beside it sees and ends before the machine has no memory left. Neither could be said from inside
// the session, and a thread of the script's own process is not ended while it makes values.
//
//   node session-mistaken.js <address of the folder's sessions.js> <file of what is done again> <megabytes at most>

import { readFileSync, writeSync } from 'node:fs'
import { Worker } from 'node:worker_threads'

const [at, fixed, most] = process.argv.slice(2)
const watch = `
const { writeSync } = require('node:fs')
setInterval(() => {
  if (process.memoryUsage.rss() <= ${Number(most)} * 2 ** 20) return
  writeSync(2, 'holds more than ${Number(most)} MB')
  process.kill(process.pid, 'SIGKILL')
}, 25)`
new Worker(watch, { eval: true }).unref()

let why = ''
try {
  const { sessions } = await import(at)
  try {
    if (sessions(JSON.parse(readFileSync(fixed, 'utf8')), 1).apart.length === 0) {
      why = 'no step, no delta, and no pair of values says it'
    }
  } catch {
    // A session that stops where the client's did not is told too.
  }
} catch (stop) {
  why = `the session does not load with it: ${stop.message}`
}
writeSync(1, why)
