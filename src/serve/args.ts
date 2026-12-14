import type { Program } from "../check/program.ts";
import { nearest } from "../errors/suggest.ts";
import type { Param } from "../syntax/expr.ts";
import { idKey, reveal, rec, show, vtext, type Value } from "../value/value.ts";
import { wordsArgs } from "../value/kind.ts";

// What an effect gave back, as `skelpy call` prints it: an Id, a number, an amount, or a text as the command takes
// it, so it can be given to the next call; anything else as a value is shown. Nothing when it gave nothing.
export function resultText(value: Value | undefined): string {
  const v = reveal(value);
  if (!v || v.t === "none") return "";
  if (v.t === "id") return idKey(v);
  if (v.t === "int") return String(v.n);
  if (v.t === "money") return String(v.cents);
  if (v.t === "text") return v.s;
  return show(v);
}

// The words after the file name in `skelpy call`, read as the effect's arguments, one word each, as a gate reads its
// message's (value/kind.ts); a word that is not of its kind says how to call it.
export function callArgs(effect: string, all: Param[], words: string[]): Value[] {
  const params = all.filter((param) => !param.secret);
  const usage = `usage: skelpy call ${effect} <file.sky>${params.map((p) => ` <${p.name}: ${p.type.name}>`).join("")}`;
  const read = wordsArgs(effect, all, words);
  if (typeof read === "string") throw new Error(`${read}. ${usage}`);
  return read;
}

// A person or an organisation is named by the 32 hex digits of their Id, and nothing near it: a wrong one would be
// someone else.
export function idFromHex(hex: string): Value {
  if (!/^[0-9a-fA-F]{32}$/.test(hex)) throw new Error(`${hex} is not an Id, which is 32 hex digits`);
  const bytes = new Uint8Array(16);
  for (let i = 0; i < 16; i++) bytes[i] = Number.parseInt(hex.slice(i * 2, i * 2 + 2), 16);
  return { t: "id", b: bytes };
}

// A call that cannot be asked as it is given: `usage` when what is missing is a word of the command, as `--in`.
export class CallMistake extends Error {
  constructor(message: string, readonly usage = false) {
    super(message);
  }
}

// A call of an effect as the operator, as `skelpy call` and an agent give it: the effect, the words of its arguments,
// and the organisation it runs in, in a program with a tenant; and what the operator's route is sent for it.
export type OperatorCall = { effect: string; args: Value[]; tenant?: Value; asked: Value };
export function operatorCall(prog: Program, where: string, effect: string, words: string[], within?: string): OperatorCall {
  const decl = prog.effects.get(effect);
  if (!decl) {
    const near = nearest(effect, prog.effects.keys());
    throw new CallMistake(`${where} has no effect ${effect}${near ? `; did you mean ${near}?` : ""}`);
  }
  const args = callArgs(effect, decl.params, words);
  const tenant = within !== undefined ? idFromHex(within) : undefined;
  if (tenant && !prog.tenant) throw new CallMistake(`--in names an organisation, and ${where} keeps none apart`, true);
  if (prog.tenant && !decl.place && !tenant && effect !== "forget") throw new CallMistake(`${effect} runs inside an organisation, so the call says which: --in <id>`, true);
  return { effect, args, ...(tenant ? { tenant } : {}), asked: rec({ effect: vtext(effect), args: { t: "list", xs: args }, ...(tenant ? { in: tenant } : {}) }) };
}

// What a forget says: forgotten, or forgotten here with the services that have not yet deleted the person.
export function forgottenText(waiting: string[]): string {
  if (!waiting.length) return "forgotten";
  const one = waiting.length === 1;
  return `forgotten here; ${waiting.join(" and ")} ${one ? "has" : "have"} not yet said ${one ? "it" : "they"} deleted the person, and the server asks again until ${one ? "it does" : "they do"}`;
}
