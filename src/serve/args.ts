import type { Param } from "../syntax/expr.ts";
import { idKey, idOfHex, reveal, show, vint, vtext, type Value } from "../value/value.ts";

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

// The words after the file name in `skelpy call`, read as the effect's arguments, one word each.
export function callArgs(effect: string, all: Param[], words: string[]): Value[] {
  const params = all.filter((param) => !param.secret);
  const usage = `usage: skelpy call ${effect} <file.sky>${params.map((p) => ` <${p.name}: ${p.type.name}>`).join("")}`;
  if (words.length !== params.length) throw new Error(`${effect} takes ${params.length} arguments, ${words.length} given. ${usage}`);
  return params.map((param, i) => {
    const word = words[i]!;
    const bad = (why: string) => new Error(`${param.name} is ${param.type.name}: ${why}. ${usage}`);
    if (param.type.name === "Text") return vtext(word);
    if (param.type.name === "Int") {
      if (!/^-?\d+$/.test(word)) throw bad(`"${word}" is not a whole number`);
      return vint(BigInt(word));
    }
    if (param.type.name === "Money") {
      if (!/^-?\d+$/.test(word)) throw bad(`"${word}" is not a whole number of minor units`);
      return { t: "money", cents: BigInt(word), cur: (param.type.arg?.name ?? "eur").toUpperCase() };
    }
    if (param.type.name === "Id") {
      const id = idOfHex(word);
      if (!id) throw bad(`"${word}" is not 32 hex digits`);
      return id;
    }
    throw bad("the command line cannot pass this type");
  });
}
