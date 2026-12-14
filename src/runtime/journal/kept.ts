// What a log holds that a program would lose (roadmap 6.1, docs/design/updates.md): what is stored under a name the
// program neither declares nor gives up with `retired`, and what waits in the log for an effect or a connection the
// program no longer has, or for an effect that no longer takes what it was sent. A server does not open such a log,
// and `skelpy check --log` says each, so a new version is refused before it takes over and not after.
import type { Program } from "../../check/program.ts";
import type { Crossing, PendingJob } from "../../log/log.ts";
import { argumentError } from "../../value/kind.ts";
import type { Value } from "../../value/value.ts";

export function lostByProgram(prog: Program, state: { shared: ReadonlyMap<string, Value>; pending: readonly PendingJob[]; outbox: Iterable<Crossing> }): string[] {
  const lost = new Set<string>();
  for (const name of state.shared.keys()) {
    if (prog.shared.has(name)) continue;
    lost.add(`the log holds ${name}, which the program no longer declares: declare it, name it with was, or give it up with retired ${name}`);
  }
  // An effect a message or a job runs: there, and taking what it was sent.
  const waiting = (effect: string, args: Value[], what: string) => {
    if (!effect) return;
    const fn = prog.effects.get(effect);
    if (!fn) {
      lost.add(`${what} ${effect} waits in the log, and the program no longer has ${effect}: keep it, or name it with was, until what waits for it has run`);
      return;
    }
    const wrong = argumentError(prog, effect, fn.params, args, false);
    if (wrong) lost.add(`${what} ${effect} waits in the log with what ${effect} no longer takes: ${wrong}; keep its parameters until what waits for it has run`);
  };
  for (const job of state.pending) waiting(job.name, job.args, "a job of");
  for (const job of state.outbox) {
    if (job.kind === "exec") {
      const db = job.exec?.db ?? "";
      if (db && !prog.secrets.some((secret) => secret.name === db)) lost.add(`a write to ${db} waits in the log, and the program no longer has the connection ${db}: keep it, or name it with was, until its writes are done`);
    } else if (job.kind !== "forget") waiting(job.name, job.args, job.kind === "then" ? "the then of a message, " : "a message to");
    waiting(job.elseName, job.elseArgs, "the else of a message,");
    waiting(job.thenName, job.thenArgs, "the then of a message,");
  }
  return [...lost];
}
