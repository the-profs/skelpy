// The name a person probably meant, out of the names the program has.
import type { Replace, Span } from "./errors.ts";

// Edits to turn one word into the other, where two letters swapped count as one slip.
function distance(a: string, b: string): number {
  const table: number[][] = Array.from({ length: a.length + 1 }, (_, i) => [i, ...Array<number>(b.length).fill(0)]);
  for (let j = 1; j <= b.length; j++) table[0]![j] = j;
  for (let i = 1; i <= a.length; i++) {
    for (let j = 1; j <= b.length; j++) {
      const same = a[i - 1] === b[j - 1] ? 0 : 1;
      let best = Math.min(table[i - 1]![j]! + 1, table[i]![j - 1]! + 1, table[i - 1]![j - 1]! + same);
      if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) best = Math.min(best, table[i - 2]![j - 2]! + 1);
      table[i]![j] = best;
    }
  }
  return table[a.length]![b.length]!;
}

// The nearest of `names` when it is close enough to be a slip of the keys and not another word.
export function nearest(word: string, names: Iterable<string>): string | undefined {
  const limit = Math.max(1, Math.round(word.length / 3));
  let best: string | undefined;
  let bestDistance = limit + 1;
  for (const name of names) {
    if (name === word) continue;
    const apart = distance(word.toLowerCase(), name.toLowerCase());
    if (apart < bestDistance) {
      best = name;
      bestDistance = apart;
    }
  }
  return best;
}

export function didYouMean(word: string, names: Iterable<string>): string | undefined {
  const found = nearest(word, names);
  return found ? `did you mean \`${found}\`?` : undefined;
}

// A slip of the keys the compiler is sure of: one name nearest, and no other as near. The help says it, and the
// edit makes it, `old` for `text` at the place of the mistake.
export function slip(span: Span, word: string, names: Iterable<string>): { help?: string; replace?: Replace[] } {
  const all = [...names];
  const found = nearest(word, all);
  if (!found) return {};
  const help = `did you mean \`${found}\`?`;
  const apart = distance(word.toLowerCase(), found.toLowerCase());
  const tied = all.some((name) => name !== found && name !== word && distance(word.toLowerCase(), name.toLowerCase()) === apart);
  if (tied) return { help };
  // A name of a module is written in its file by its last part: `ask` for `enrolments.ask`.
  const cut = Math.min(word.lastIndexOf("."), found.lastIndexOf("."));
  const same = cut > 0 && word.slice(0, cut) === found.slice(0, cut);
  return { help, replace: [{ span, old: word, text: found, ...(same ? { short: { old: word.slice(cut + 1), text: found.slice(cut + 1) } } : {}) }] };
}

// A name of a module is written in its file by itself, `admitted`, and known to the program as
// `enrolments.admitted`, so in a module a short name is held to the module's own names too, written short.
export function slipInFile(span: Span, word: string, names: Iterable<string>): { help?: string; replace?: Replace[] } {
  const module = span.file?.endsWith(".sky") ? span.file.slice(0, -4).split("/").join(".") : "";
  const all = [...names];
  const own = module && !word.includes(".") ? all.filter((name) => name.startsWith(`${module}.`)).map((name) => name.slice(module.length + 1)) : [];
  return slip(span, word, [...all, ...own]);
}
