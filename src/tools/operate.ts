// What an agent reads of a running server (roadmap 6.3, docs/design/operate.md): a stored value or a row as it is
// now, the last events, `why`, the server's log, and the windows. The server answers them on its operator's route,
// to this machine with the token of its log's lock and to another signed with an operator's key; `skelpy mcp` asks
// them. A person's value is never given in clear.
import { createHmac } from "crypto";
import { logHolder } from "../log/disk.ts";
import { operatorText } from "../runtime/call/admit.ts";
import type { World } from "../runtime/world.ts";
import { encode } from "../value/codec.ts";
import { jsonOf } from "../value/json.ts";
import { rowAt } from "../value/rows.ts";
import { field, idKey, idOfHex, rec, setField, shortId, vint, vtext, type Value } from "../value/value.ts";
import { fieldsAt, valuePath, whyHistory } from "./why.ts";

export const READS = ["state", "events", "logs", "windows", "why"] as const;
export type Read = (typeof READS)[number];

// The most a read gives back: events and lines of the log.
const READ_MAX = 100;
const PERSON = "a person's value";
// How long a read waits for the server.
const READ_MS = 10_000;

// What a stamp of the operator's key signs for a read: its own name, which no effect can have, and its arguments.
export function readName(read: Read): string {
  return `read:${read}`;
}

// A read, answered by the server that runs: JSON, or an error that says why.
export function readRunning(world: World, read: Read, args: string[]): unknown {
  const named = new Map([...world.named].map(([name, id]) => [idKey(id), `the ${name}`]));
  const who = (caller: Value) => named.get(idKey(caller)) ?? (caller.t === "id" ? shortId(caller) : "someone");
  const count = (word: string | undefined) => Math.min(READ_MAX, Math.max(1, Number.parseInt(word ?? "", 10) || 20));
  switch (read) {
    case "state": {
      const { name, id, fields } = valuePath(world.prog, args[0] ?? "");
      let value = world.readSeen(name) ?? { t: "none" };
      if (id !== undefined) {
        const rows = value.t === "list" ? value.xs : [];
        const at = rowAt(rows, idOfHex(id)!);
        if (at < 0) return { path: args[0], found: false };
        value = rows[at]!;
      }
      return { path: args[0], found: true, value: jsonOf(fieldsAt(value, fields), () => PERSON) };
    }
    case "events": {
      const all = world.history();
      const after = args[0] !== undefined && args[0] !== "" ? BigInt(args[0]) : null;
      const chosen = after === null ? all.slice(-count(args[1])) : all.filter((event) => event.seq > after).slice(0, count(args[1]));
      return chosen.map((event) => ({
        seq: Number(event.seq),
        time: new Date(Number(event.time)).toISOString(),
        effect: event.name,
        by: who(event.caller),
        changed: event.writes.t === "rec" ? event.writes.f.map(([name]) => name) : [],
      }));
    }
    case "logs":
      return world.logs.slice(-count(args[0]));
    case "windows": {
      const screens: Record<string, { here: number; elsewhere: number }> = {};
      const summary = world.presenceSummary();
      for (const one of summary.t === "list" ? summary.xs : []) {
        const screen = field(one, "screen");
        if (screen?.t !== "text") continue;
        (screens[screen.s] ??= { here: 0, elsewhere: 0 }).here++;
      }
      for (const [, state] of world.sessions) if (state.remote) (screens[state.screen] ??= { here: 0, elsewhere: 0 }).elsewhere++;
      return screens;
    }
    case "why":
      return whyHistory(world.prog, world.history(), args[0] ?? "", world.named);
  }
}

// Where a running server is, for `skelpy call` and `skelpy mcp`: on this machine by its log's lock, or at an
// address with the operator's key.
export type Running = { log: string } | { remote: string; key: string; keyId: string };

// What the operator's route answers: a call's outcome, a read's value, or what an operation of this machine gives.
export type OperatorAnswer = { ok: boolean; failure?: string; reject?: string; result?: string; erasing?: string[]; value?: unknown; bytes?: number; path?: string; code?: string; minutes?: number; gone?: number };

// What a stamp of the operator's key signs: a call's effect, its arguments, and its organisation, or a read's name.
export type Signed = { name: string; args: Value[]; tenant?: Value };

// One request to the operator's route of a running server: on this machine with the token of its log's lock, and at
// another address signed with the operator's key. Null when no server holds the log on this machine. A refusal of the
// route is an error that says it; an outcome, refused by the program or not, is the answer.
export async function askOperator(running: Running, asked: Value, signs?: Signed, timeoutMs?: number): Promise<OperatorAnswer | null> {
  const signal = timeoutMs !== undefined ? AbortSignal.timeout(timeoutMs) : undefined;
  let res: Response;
  let who = "the server";
  if ("log" in running) {
    const holder = logHolder(running.log);
    if (!holder) return null;
    if (!holder.port || !holder.token) throw new Error(`${running.log} is open in process ${holder.pid}; try again when it is done`);
    who = `the server in process ${holder.pid}`;
    res = await fetch(`http://127.0.0.1:${holder.port}/operator`, { method: "POST", headers: { "x-skelpy-operator": holder.token }, body: encode(asked), signal });
  } else {
    if (!signs) throw new Error("only a call or a read is asked of a server on another machine");
    const nonce = crypto.randomUUID();
    const time = BigInt(Date.now());
    const signature = createHmac("sha256", running.key).update(operatorText(signs.name, signs.args, time, nonce, signs.tenant)).digest("hex");
    const stamp = rec({ key: vtext(running.keyId), nonce: vtext(nonce), time: vint(time), signature: vtext(signature) });
    res = await fetch(new URL("/operator", running.remote), { method: "POST", body: encode(setField(asked, "stamp", stamp)), signal });
  }
  const text = await res.text();
  let answer: OperatorAnswer | null = null;
  try {
    answer = JSON.parse(text) as OperatorAnswer;
  } catch {
    // A refusal of the route is a word, not JSON.
  }
  if (!res.ok || !answer) throw new Error(answer?.failure ?? `${who} refused: ${res.status}`);
  return answer;
}

// A read asked of a running server: null when none holds the log on this machine.
export async function askRunning(running: Running, read: Read, args: string[]): Promise<unknown> {
  const xs = args.map(vtext);
  const answer = await askOperator(running, rec({ read: vtext(read), args: { t: "list", xs } }), { name: readName(read), args: xs }, READ_MS);
  if (answer === null) return null;
  if (!answer.ok) throw new Error(answer.failure ?? "the server refused the read");
  return answer.value;
}

// The arguments of a read as the operator's route receives them: texts, each a word.
export function readArgs(asked: Value): string[] | null {
  const args = field(asked, "args");
  if (args?.t !== "list" || args.xs.some((one) => one.t !== "text")) return null;
  return args.xs.map((one) => (one as { s: string }).s);
}

