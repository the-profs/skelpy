// The texts a window is given: for each set of files of texts a view reads, those of one language, the window's own.
// It is the local `language` of its screen when it has one, then each language its browser prefers, then the first
// file's. A window is sent only its language, and is sent it again when its language changes.
import type { Program } from "../../check/program.ts";
import { rec, vint, vtext, type Value } from "../../value/value.ts";
import type { SessionState } from "./presence.ts";

// The language of each set the window reads, by the set.
export function languagesOf(prog: Program, state: SessionState | undefined): Map<string, string> {
  const local = state?.locals.get("language");
  const wanted = [...(local?.t === "text" ? [local.s] : []), ...(state?.languages ?? [])].map((one) => one.toLowerCase());
  const out = new Map<string, string>();
  for (const [set, { languages }] of prog.texts) out.set(set, pick(languages, wanted));
  return out;
}

// The first language wanted that the files give, exactly or by its first part, `it` for `it-CH`, and the first file's
// when none is.
function pick(languages: string[], wanted: string[]): string {
  for (const one of wanted) {
    if (languages.includes(one)) return one;
    const base = one.split("-")[0]!;
    const near = languages.find((language) => language === base || language.split("-")[0] === base);
    if (near) return near;
  }
  return languages[0]!;
}

// What the window is given of them: under `t:` and the set and the key, the parts of each text, a text or the place
// of an argument.
export function textsValue(prog: Program, chosen: Map<string, string>): Value {
  const out: Record<string, Value> = {};
  for (const [set, language] of chosen) {
    for (const [key, parts] of prog.texts.get(set)!.table.get(language)!) {
      out[`t:${set}:${key}`] = { t: "list", xs: parts.map((part) => (typeof part === "number" ? vint(BigInt(part)) : vtext(part))) };
    }
  }
  return rec(out);
}

export function saidOf(chosen: Map<string, string>): string {
  return [...chosen].map(([set, language]) => `${set}=${language}`).join("\n");
}
