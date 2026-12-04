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
// After this many rows dropped the places are built again, which costs a pass over the list.
const GONE = 64;

// A row answers to a key when it is the key (a list of ids) or carries it as its `id`.
export function sameRow(item: Value, key: Value): boolean {
  return equal(item, key) || equal(reveal(field(item, "id")) ?? NONE, key);
}

// `map` holds the place of each id as it was when the places were built, and the place of a row added
// since. `gone` lists the places, in that count, of the rows dropped since, in order. A row after a
// dropped one sits one place lower in the list than in `map`, and `adjusted` says by how many.
type Places = { map: Map<string, number>; gone: readonly number[] };

const places = new WeakMap<readonly Value[], Places>();
// How many times a place was read back and found wrong. A list made by one write after another never has one, and a test says so.
export const placeStats = { wrong: 0, built: 0 };
// A list that has been asked once. Its places are built when it is asked again, so a list made to be read once is scanned and not indexed.
const asked = new WeakSet<readonly Value[]>();
// Maps in which two rows answer to one id, where a place cannot name one row alone.
const twins = new WeakSet<Map<string, number>>();

function scalar(v: Value): boolean {
  return v.t === "id" || v.t === "text" || v.t === "int" || v.t === "money" || v.t === "bool" || v.t === "tag";
}

// An id is its hex digits. Any other kind has its type in front, so the text "7" and the number 7
// are two keys, as `equal` says, and neither is the digits of an id.
function nameOf(v: Value): string {
  return v.t === "id" ? idKey(v) : `${v.t}:${idKey(v)}`;
}

// What a row answers to, or undefined when no scalar key can match it.
function identity(item: Value): string | undefined {
  const own = item.t === "rec" ? reveal(field(item, "id")) : item;
  return own && scalar(own) ? nameOf(own) : undefined;
}

function build(xs: readonly Value[]): Places {
  placeStats.built++;
  const map = new Map<string, number>();
  for (let i = 0; i < xs.length; i++) {
    const id = identity(xs[i]!);
    if (id === undefined) continue;
    if (map.has(id)) twins.add(map);
    else map.set(id, i);
  }
  const built = { map, gone: [] };
  places.set(xs, built);
  return built;
}

// The place in the list of a place in the map, or -1 for a row that has been dropped.
function adjusted(gone: readonly number[], raw: number): number {
  let low = 0;
  let high = gone.length;
  while (low < high) {
    const mid = (low + high) >> 1;
    if (gone[mid]! < raw) low = mid + 1;
    else high = mid;
  }
  return gone[low] === raw ? -1 : raw - low;
}

// The place in the map of a place in the list.
function rawOf(gone: readonly number[], at: number): number {
  let raw = at;
  for (const dropped of gone) {
    if (dropped > raw) break;
    raw++;
  }
  return raw;
}

// The place of the first row that answers to the key, or -1. A write passes `carried`, because the list
// it makes takes the places on, so they are worth building at once. A read of a list that nothing has
// asked before scans it, and builds the places if the same list is asked again.
export function rowAt(xs: readonly Value[], key: Value, carried = false): number {
  if (xs.length < SMALL || !scalar(key)) return xs.findIndex((item) => sameRow(item, key));
  let held = places.get(xs);
  if (!held) {
    if (!carried && !asked.has(xs)) {
      asked.add(xs);
      return xs.findIndex((item) => sameRow(item, key));
    }
    held = build(xs);
  }
  const raw = held.map.get(nameOf(key));
  if (raw === undefined) return -1;
  const at = adjusted(held.gone, raw);
  if (at < 0) return -1;
  // A list that shares its places with a sibling may not hold what the places say.
  if (at < xs.length && sameRow(xs[at]!, key)) return at;
  placeStats.wrong++;
  return xs.findIndex((item) => sameRow(item, key));
}

// `next` is `prev` with the rows from `from` up to `to` replaced or added, and every other row the
// same, or with the one row at `from` dropped when `to` is `from` and `next` is one row shorter. It
// takes the places of `prev` when no row changed what it answers to, so the next lookup is as cheap as
// the last. The map is shared, not copied. It only gains places beyond the end of the shorter list,
// and a lookup checks what it finds.
export function carryRows(prev: readonly Value[], next: readonly Value[], from: number, to: number) {
  const held = places.get(prev);
  if (!held || places.has(next)) return;
  if (next.length === prev.length - 1 && from === to) {
    // The places of the rows after it move up by one, which `gone` says without a pass over the list.
    if (held.gone.length >= GONE || twins.has(held.map)) return;
    const raw = rawOf(held.gone, from);
    const at = held.gone.findIndex((dropped) => dropped > raw);
    const gone = at < 0 ? [...held.gone, raw] : [...held.gone.slice(0, at), raw, ...held.gone.slice(at)];
    places.set(next, { map: held.map, gone });
    return;
  }
  if (next.length < prev.length) return;
  // A row put in the middle moves every row after it.
  if (next.length > prev.length && to !== next.length) return;
  for (let i = from; i < to; i++) {
    const id = identity(next[i]!);
    if (i < prev.length) {
      if (id !== identity(prev[i]!)) return;
    } else if (id !== undefined) {
      // An id that was dropped and is written again takes a new place. One that is still there has two rows.
      // The place may already be there, put by the write that made the list this one is made from.
      const old = held.map.get(id);
      const here = i + held.gone.length;
      if (old === here) continue;
      if (old !== undefined && adjusted(held.gone, old) >= 0) twins.add(held.map);
      else held.map.set(id, here);
    }
  }
  places.set(next, held);
}

const KINDS = ["id", "text", "int", "money", "bool", "tag"];

// The places of the rows whose id is written as `text` (a person's marks name their row so). The
// kind of the id is not in the text, so a row of any kind that is written so is a hit. It is null
// when the places cannot say, which is a list that holds two rows with one id, and the caller then
// reads the whole list.
export function rowsWritten(xs: readonly Value[], text: string): number[] | null {
  const named = (kind: string) => (kind === "id" ? text : `${kind}:${text}`);
  if (xs.length < SMALL) {
    const hits: number[] = [];
    xs.forEach((item, at) => {
      const id = identity(item);
      if (id !== undefined && KINDS.some((kind) => named(kind) === id)) hits.push(at);
    });
    return hits;
  }
  const held = places.get(xs) ?? build(xs);
  if (twins.has(held.map)) return null;
  const hits: number[] = [];
  for (const kind of KINDS) {
    const raw = held.map.get(named(kind));
    if (raw === undefined) continue;
    const at = adjusted(held.gone, raw);
    if (at < 0) continue;
    // A place that the list does not agree with is a list that shares its places with another.
    if (at >= xs.length || identity(xs[at]!) !== named(kind)) return null;
    hits.push(at);
  }
  return hits;
}

// Whether the list may hold two rows with one id, as far as its places say. A list not asked for yet is not known to.
export function hasTwins(xs: readonly Value[]): boolean {
  const held = places.get(xs);
  return held ? twins.has(held.map) : false;
}
