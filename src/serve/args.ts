import type { Param } from "../syntax/expr.ts";
import { vint, vtext, type Value } from "../value/value.ts";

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
      if (!/^[0-9a-f]{32}$/i.test(word)) throw bad(`"${word}" is not 32 hex digits`);
      const b = new Uint8Array(16);
      for (let k = 0; k < 16; k++) b[k] = Number.parseInt(word.slice(k * 2, k * 2 + 2), 16);
      return { t: "id", b };
    }
    throw bad("the command line cannot pass this type");
  });
}
