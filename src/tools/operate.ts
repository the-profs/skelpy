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
import { field, idKey, idOfHex, rec, shortId, vint, vtext, type Value } from "../value/value.ts";
import { fieldsAt, valuePath, whyHistory } from "./why.ts";

export const READS = ["state", "events", "logs", "windows", "why"] as const;
export type Read = (typeof READS)[number];

// The most a read gives back: events and lines of the log.
const READ_MAX = 100;
const PERSON = "a person's value";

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

// Where a running server is, for `skelpy mcp`: on this machine by its log's lock, or at an address with the
// operator's key.
export type Running = { log: string } | { remote: string; key: string; keyId: string };

// A read asked of a running server: null when none holds the log on this machine.
export async function askRunning(running: Running, read: Read, args: string[]): Promise<unknown> {
  const asked = rec({ read: vtext(read), args: { t: "list", xs: args.map(vtext) } });
  let res: Response;
  if ("log" in running) {
    const holder = logHolder(running.log);
    if (!holder) return null;
    if (!holder.port || !holder.token) throw new Error(`${running.log} is open in process ${holder.pid}, which does not answer reads`);
    res = await fetch(`http://127.0.0.1:${holder.port}/operator`, { method: "POST", headers: { "x-skelpy-operator": holder.token }, body: encode(asked), signal: AbortSignal.timeout(10_000) });
  } else {
    const nonce = crypto.randomUUID();
    const time = BigInt(Date.now());
    const xs = args.map(vtext);
    const signature = createHmac("sha256", running.key).update(operatorText(readName(read), xs, time, nonce)).digest("hex");
    const stamp = rec({ key: vtext(running.keyId), nonce: vtext(nonce), time: vint(time), signature: vtext(signature) });
    res = await fetch(new URL("/operator", running.remote), { method: "POST", body: encode(rec({ read: vtext(read), args: { t: "list", xs }, stamp })), signal: AbortSignal.timeout(10_000) });
  }
  const answer = (await res.json()) as { ok: boolean; value?: unknown; failure?: string };
  if (!res.ok || !answer.ok) throw new Error(answer.failure ?? `the server refused: ${res.status}`);
  return answer.value;
}

// The arguments of a read as the operator's route receives them: texts, each a word.
export function readArgs(asked: Value): string[] | null {
  const args = field(asked, "args");
  if (args?.t !== "list" || args.xs.some((one) => one.t !== "text")) return null;
  return args.xs.map((one) => (one as { s: string }).s);
}

