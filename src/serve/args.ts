import type { Param } from "../syntax/expr.ts";
import { idKey, reveal, show, type Value } from "../value/value.ts";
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
