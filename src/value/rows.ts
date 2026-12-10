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
  carryLookups(prev, next, from, to);
  carryPlaces(prev, next, from, to);
}

function carryPlaces(prev: readonly Value[], next: readonly Value[], from: number, to: number) {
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

// What a field holds, as a string that two values share when they are equal, or null for a value that
// is not one scalar (a list, a record), which a string cannot stand for. The kind is part of it, so the
// text "7" and the number 7 are two.
export function fingerprint(value: Value | undefined): string | null {
  if (!value) return "missing";
  switch (value.t) {
    case "int":
      return `i:${value.n}`;
    case "text":
      return `t:${value.s}`;
    case "bool":
      return value.v ? "b:1" : "b:0";
    case "none":
      return "none";
    case "tag":
      return `tag:${value.name}`;
    case "money":
      return `m:${value.cents}:${value.cur}`;
    case "id":
      return `id:${idKey(value)}`;
    default:
      return null;
  }
}

// The rows of a list by what one of their fields holds. A row that has no such field, or whose field
// has no fingerprint, is `loose`, and the reader tests it itself. `total` is the rows the sets hold, which
// is the length of the list when they are right.
// `changes` counts, for each value, the rows that came to hold it or left it, and `looseChanges` the loose rows, so a
// reader that kept what it found for a value knows whether it is still right; `gen` tells one lookup from another.
type Lookup = { found: Map<string, Set<Value>>; loose: Set<Value>; total: number; gen: number; changes: Map<string, number>; looseChanges: number };

let lookupGen = 0;

const lookups = new WeakMap<readonly Value[], Map<string, Lookup>>();
// How many times a lookup was built by a pass over the list. A list made by one write after another never builds one again, and a test says so.
export const lookupStats = { built: 0 };

function printOf(row: Value, name: string): string | null {
  const own = row.t === "rec" ? row.f.find(([key]) => key === name) : undefined;
  return own ? fingerprint(reveal(own[1]) ?? NONE) : null;
}

function enter(held: Lookup, name: string, row: Value) {
  const print = printOf(row, name);
  const set = print === null ? held.loose : (held.found.get(print) ?? held.found.set(print, new Set()).get(print)!);
  if (set.has(row)) return;
  set.add(row);
  held.total++;
  changed(held, print);
}

function leave(held: Lookup, name: string, row: Value) {
  const print = printOf(row, name);
  const set = print === null ? held.loose : held.found.get(print);
  if (!set?.delete(row)) return;
  held.total--;
  changed(held, print);
  if (print !== null && set.size === 0) held.found.delete(print);
}

function changed(held: Lookup, print: string | null) {
  if (print === null) held.looseChanges++;
  else held.changes.set(print, (held.changes.get(print) ?? 0) + 1);
}

// What the rows whose field holds `print` are at, as a text that changes whenever one of them, or a loose row, comes
// or goes or is written; null when the list has no lookup of the field that is right. A reader that kept what it
// found for `print` with this text finds it right while the text is the same.
export function rowsStamp(xs: readonly Value[], name: string, print: string): string | null {
  const held = lookups.get(xs)?.get(name);
  if (!held || held.total !== xs.length) return null;
  return `${held.gen}:${held.changes.get(print) ?? 0}:${held.looseChanges}`;
}

function lookupBy(xs: readonly Value[], name: string): Lookup {
  let byField = lookups.get(xs);
  if (!byField) lookups.set(xs, (byField = new Map()));
  const held = byField.get(name);
  if (held && held.total === xs.length) return held;
  lookupStats.built++;
  const built: Lookup = { found: new Map(), loose: new Set(), total: 0, gen: ++lookupGen, changes: new Map(), looseChanges: 0 };
  for (const row of xs) enter(built, name, row);
  byField.set(name, built);
  return built;
}

// `next` is `prev` with the rows from `from` up to `to` replaced or added, or the one row at `from`
// dropped, as `carryRows` says. The lookups pass to `next` and are changed by those rows alone. They
// leave `prev`, which builds them again if it is read, so a list that was set aside is never wrong.
function carryLookups(prev: readonly Value[], next: readonly Value[], from: number, to: number) {
  const byField = lookups.get(prev);
  if (!byField || lookups.has(next)) return;
  const dropped = next.length === prev.length - 1 && from === to;
  const added = next.length > prev.length && to === next.length;
  if (!dropped && !added && next.length !== prev.length) return;
  for (const [name, held] of byField) {
    if (dropped) {
      leave(held, name, prev[from]!);
      continue;
    }
    for (let i = from; i < to; i++) {
      if (i < prev.length) {
        if (prev[i] === next[i]) continue;
        leave(held, name, prev[i]!);
      }
      enter(held, name, next[i]!);
    }
  }
  lookups.set(next, byField);
  lookups.delete(prev);
}

// The rows of the list whose field holds what `print` stands for, and the rows that must be tested
// because no fingerprint tells, in the order of the list.
export function rowsWith(xs: readonly Value[], name: string, print: string): Value[] {
  const held = lookupBy(xs, name);
  // One row object in two places is held once, so the sets cannot say which rows there are: every row is tested.
  if (held.total !== xs.length) return xs.slice();
  const hit = held.found.get(print);
  const rows = hit ? [...hit, ...held.loose] : [...held.loose];
  if (rows.length < 2) return rows;
  // A row is found by its id where the list can say it. Where it cannot, the list is read once.
  const at = rows.map((row) => {
    const id = row.t === "rec" ? reveal(field(row, "id")) : undefined;
    const place = id && scalar(id) ? rowAt(xs, id, true) : -1;
    return place >= 0 && xs[place] === row ? place : -1;
  });
  if (at.every((place) => place >= 0)) {
    return rows.map((row, i) => [at[i]!, row] as const).sort((a, b) => a[0] - b[0]).map(([, row]) => row);
  }
  const order = new Map<Value, number>();
  xs.forEach((row, place) => order.set(row, place));
  return rows.sort((a, b) => order.get(a)! - order.get(b)!);
}
