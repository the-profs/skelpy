// What each character is, a letter, a mark of one, a digit, a sign, as Unicode says it, written to
// crates/skelpy-core/data/letters.txt, which the patterns of a program read (`\w`, `\p{Lu}`), so a pattern finds the same
// in a server and in every browser, whatever Unicode each of them knows.
// The file is one line: from the first character on, so many of a kind, a small letter for the kind and how many in base
// 36, its digits capital, and `z` for so many pairs of a capital letter and a small one. `node scripts/letters.ts` writes
// it. With `--check`, it writes nothing and exits 1 when a character that both know is not to this system what the file
// says of it.
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";

const LETTERS = join(import.meta.dirname, "..", "crates/skelpy-core/data/letters.txt");
const CHARACTERS = 0x110000;
const PAIR = "z";

// The kinds, by the letter the file writes each with; `x` is every character of none of them, one not assigned among
// them.
const KINDS: [string, RegExp][] = [
  ["u", /^\p{Lu}$/u],
  ["l", /^\p{Ll}$/u],
  ["o", /^[\p{Lt}\p{Lm}\p{Lo}]$/u],
  ["m", /^\p{M}$/u],
  ["d", /^\p{Nd}$/u],
  ["r", /^\p{Nl}$/u],
  ["n", /^\p{No}$/u],
  ["c", /^\p{Pc}$/u],
  ["p", /^[\p{Pd}\p{Ps}\p{Pe}\p{Pi}\p{Pf}\p{Po}]$/u],
  ["s", /^\p{S}$/u],
];
const OTHER = "x";

function kindOf(code: number): string {
  // Half of a pair of UTF-16 is not a character.
  if (code >= 0xd800 && code < 0xe000) return OTHER;
  const char = String.fromCodePoint(code);
  return KINDS.find(([, is]) => is.test(char))?.[0] ?? OTHER;
}

// How many, as the file writes it.
const count = (n: number) => n.toString(36).toUpperCase();

function written(): string {
  let text = "";
  let at = 0;
  const kinds = Array.from({ length: CHARACTERS }, (_, code) => kindOf(code));
  while (at < CHARACTERS) {
    let pairs = 0;
    while (kinds[at + 2 * pairs] === "u" && kinds[at + 2 * pairs + 1] === "l") pairs++;
    if (pairs > 1) {
      text += PAIR + count(pairs);
      at += 2 * pairs;
      continue;
    }
    let n = 1;
    while (at + n < CHARACTERS && kinds[at + n] === kinds[at]) n++;
    text += kinds[at]! + count(n);
    at += n;
  }
  return `${text}\n`;
}

// The kinds the file gives, a character each.
function read(): string[] {
  const kinds: string[] = [];
  for (const [, kind, many] of readFileSync(LETTERS, "utf8").matchAll(/([a-z])([0-9A-Z]+)/g)) {
    for (let n = Number.parseInt(many!, 36); n > 0; n--) kinds.push(...(kind === PAIR ? ["u", "l"] : [kind!]));
  }
  return kinds;
}

if (process.argv[2] === "--check") {
  const kinds = read();
  const wrong = kinds.flatMap((kind, code) => {
    const here = kindOf(code);
    return kind === here || kind === OTHER || here === OTHER ? [] : [`U+${code.toString(16)} is ${kind} there and ${here} here`];
  });
  if (kinds.length !== CHARACTERS) wrong.push(`the file is of ${kinds.length} characters, and there are ${CHARACTERS}`);
  for (const line of wrong) console.error(line);
  if (wrong.length) {
    console.error("node scripts/letters.ts writes them again");
    process.exit(1);
  }
  console.log("the characters are what this system's Unicode says");
} else {
  const text = written();
  writeFileSync(LETTERS, text);
  console.log(`${text.length} bytes in ${LETTERS}, of Unicode ${process.versions.unicode}`);
}
