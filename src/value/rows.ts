// Finding the row of a collection that answers to a key, without reading the other rows.
//
// A write by index, `orders[id] <- row`, used to scan the list for the row. The place of each row
// is now kept beside its list, found once and then carried to the list that the next write
// makes, so a write costs the rows it touches and not the rows the collection holds.
//
// The places are only a hint that is checked before it is used. A hit is read back and compared
// with the key, and a list that does not agree with its places is scanned. A list that was not
// asked for before has no places and builds them on the first lookup.
import { equal, field, idKey, NONE, reveal, type Value } from "./value.ts";

// Below this many rows a scan is cheaper than a map.
const SMALL = 32;

// A row answers to a key when it is the key (a list of ids) or carries it as its `id`.
export function sameRow(item: Value, key: Value): boolean {
  return equal(item, key) || equal(reveal(field(item, "id")) ?? NONE, key);
}

const places = new WeakMap<readonly Value[], Map<string, number>>();
// Places that two rows answer to, where a place cannot name one row alone.
const shared = new WeakSet<Map<string, number>>();

function scalar(v: Value): boolean {
  return v.t === "id" || v.t === "text" || v.t === "int" || v.t === "money" || v.t === "bool" || v.t === "tag";
}

// The type goes in front, so the text "7" and the number 7 are two keys, as `equal` says.
function nameOf(v: Value): string {
  return `${v.t}:${idKey(v)}`;
}

// What a row answers to, or undefined when no scalar key can match it.
function identity(item: Value): string | undefined {
  const own = item.t === "rec" ? reveal(field(item, "id")) : item;
  return own && scalar(own) ? nameOf(own) : undefined;
}

function build(xs: readonly Value[]): Map<string, number> {
  const map = new Map<string, number>();
  for (let i = 0; i < xs.length; i++) {
    const id = identity(xs[i]!);
    if (id === undefined) continue;
    if (map.has(id)) shared.add(map);
    else map.set(id, i);
  }
  places.set(xs, map);
  return map;
}

// The place of the first row that answers to the key, or -1.
export function rowAt(xs: readonly Value[], key: Value): number {
  if (xs.length < SMALL || !scalar(key)) return xs.findIndex((item) => sameRow(item, key));
  const at = (places.get(xs) ?? build(xs)).get(nameOf(key));
  if (at === undefined) return -1;
  // A list that shares its places with a sibling may not hold what the places say.
  return at < xs.length && sameRow(xs[at]!, key) ? at : xs.findIndex((item) => sameRow(item, key));
}

// `next` is `prev` with the rows from `from` up to `to` replaced or added, and every other row
// the same. It takes the places of `prev` when no row changed what it answers to, so the next
// lookup is as cheap as the last. The places are shared, not copied: they only ever gain a place
// beyond the end of the shorter list, and a lookup checks what it finds.
export function carryRows(prev: readonly Value[], next: readonly Value[], from: number, to: number) {
  const map = places.get(prev);
  if (!map || places.has(next) || next.length < prev.length) return;
  // A row put in the middle moves every row after it.
  if (next.length > prev.length && to !== next.length) return;
  for (let i = from; i < to; i++) {
    const id = identity(next[i]!);
    if (i < prev.length) {
      if (id !== identity(prev[i]!)) return;
    } else if (id !== undefined) {
      if (map.has(id)) shared.add(map);
      else map.set(id, i);
    }
  }
  places.set(next, map);
}

const KINDS = ["id", "text", "int", "money", "bool", "tag"];

// The places of the rows whose id is written as `text` (a person's marks name their row so). The
// kind of the id is not in the text, so a row of any kind that is written so is a hit. It is null
// when the places cannot say, which is a list that holds two rows with one id, and the caller then
// reads the whole list.
export function rowsWritten(xs: readonly Value[], text: string): number[] | null {
  if (xs.length < SMALL) {
    const hits: number[] = [];
    xs.forEach((item, at) => {
      const id = identity(item);
      if (id !== undefined && id.slice(id.indexOf(":") + 1) === text) hits.push(at);
    });
    return hits;
  }
  const map = places.get(xs) ?? build(xs);
  if (shared.has(map)) return null;
  const hits: number[] = [];
  for (const kind of KINDS) {
    const at = map.get(`${kind}:${text}`);
    // A place that the list does not agree with is a list that shares its places with another.
    if (at === undefined) continue;
    if (at >= xs.length || identity(xs[at]!) !== `${kind}:${text}`) return null;
    hits.push(at);
  }
  return hits;
}
