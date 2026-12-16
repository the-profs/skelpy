// The order a flow sorts its rows in, by a field of its view, the same on every system and in every build: numbers
// by their value, an amount by its currency and then its value, truth after untruth, an identity by its bytes, a tag
// in the order its kind declares its tags, `none` before any value, and a text by its letters as a person reads
// them, without regard to case or accents, `apple`, `Banana`, `cherry`, `Éclair`, and then, between two texts that
// read the same, by their characters. What is none of these is put after them by its text.
import { reveal, show, type Value } from "./value.ts";

// The letters of a text as the order reads them: each character apart from its accents, in small letters.
export function textKey(text: string): string {
  return text.normalize("NFD").replace(/\p{M}/gu, "").toLowerCase();
}

// Two texts by the code points of their characters, as Rust compares its strings.
export function compareCodePoints(a: string, b: string): number {
  const x = [...a];
  const y = [...b];
  for (let i = 0; i < Math.min(x.length, y.length); i++) {
    const p = x[i]!.codePointAt(0)!;
    const q = y[i]!.codePointAt(0)!;
    if (p !== q) return p < q ? -1 : 1;
  }
  return x.length === y.length ? 0 : x.length < y.length ? -1 : 1;
}

export function compareTexts(a: string, b: string): number {
  return compareCodePoints(textKey(a), textKey(b)) || compareCodePoints(a, b);
}

// Where a kind of value goes among the others, when two of different kinds are compared.
function rank(v: Value): number {
  switch (v.t) {
    case "none":
      return 0;
    case "bool":
      return 1;
    case "int":
      return 2;
    case "money":
      return 3;
    case "text":
      return 4;
    case "tag":
      return 5;
    case "id":
      return 6;
    default:
      return 7;
  }
}

// `tags` are the tags of the field's kind, in the order it declares them, when it is an enum.
export function compareForSort(a: Value | undefined, b: Value | undefined, tags: readonly string[] = []): number {
  a = reveal(a);
  b = reveal(b);
  if (!a && !b) return 0;
  if (!a) return -1;
  if (!b) return 1;
  if (a.t === "some" && b.t === "some") return compareForSort(a.v, b.v, tags);
  if (a.t === "some") return compareForSort(a.v, b, tags);
  if (b.t === "some") return compareForSort(a, b.v, tags);
  const ra = rank(a);
  const rb = rank(b);
  if (ra !== rb) return ra < rb ? -1 : 1;
  if (a.t === "int" && b.t === "int") return a.n < b.n ? -1 : a.n > b.n ? 1 : 0;
  if (a.t === "bool" && b.t === "bool") return a.v === b.v ? 0 : a.v ? 1 : -1;
  if (a.t === "money" && b.t === "money") return compareCodePoints(a.cur, b.cur) || (a.cents < b.cents ? -1 : a.cents > b.cents ? 1 : 0);
  if (a.t === "text" && b.t === "text") return compareTexts(a.s, b.s);
  if (a.t === "tag" && b.t === "tag") {
    // A tag of a module, `orders.Paid`, is its kind's `Paid`.
    const x = tags.indexOf(show(a));
    const y = tags.indexOf(show(b));
    if (x !== y) return x < 0 ? 1 : y < 0 ? -1 : x < y ? -1 : 1;
    return compareCodePoints(a.name, b.name);
  }
  if (a.t === "id" && b.t === "id") {
    for (let i = 0; i < 16; i++) if (a.b[i] !== b.b[i]) return a.b[i]! < b.b[i]! ? -1 : 1;
    return 0;
  }
  return compareTexts(show(a), show(b));
}
