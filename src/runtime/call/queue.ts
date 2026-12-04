import { effectNeeds } from "../../check/effect/effects.ts";
import type { Program, QueueNeed } from "../../check/program.ts";
import { idKey, NONE, type Value } from "../../value/value.ts";

export type Slot = { exclusive: number; intents: number; since: bigint; pin: number; wall: number };

export function emptySlot(): Slot {
  return { exclusive: 0, intents: 0, since: 0n, pin: 0, wall: 0 };
}

export function waitExpired(at: bigint, wall: number, time: bigint, now = Date.now()): boolean {
  return time - at > 1000n || now - wall > 1000;
}

export function pinSlot(slots: Map<string, Slot>, key: string, time: bigint, now = Date.now()) {
  const slot = slots.get(key) ?? emptySlot();
  if (slot.pin === 0 && slot.exclusive === 0 && slot.intents === 0) {
    slot.since = time;
    slot.wall = now;
  }
  slot.pin++;
  slots.set(key, slot);
}

export function unpinSlot(slots: Map<string, Slot>, key: string): boolean {
  const slot = slots.get(key);
  if (!slot || slot.pin === 0) return false;
  slot.pin--;
  return true;
}

export function touchSlots(slots: Map<string, Slot>, needs: QueueNeed[], time: bigint, now = Date.now()) {
  for (const need of needs) {
    const slot = slots.get(need.key);
    if (!slot) continue;
    slot.since = time;
    slot.wall = now;
  }
}

export function resolveQueueNeeds(prog: Program, effect: string, params: string[], args: Value[], caller: Value): QueueNeed[] {
  const seen = new Set<string>();
  const needs: QueueNeed[] = [];
  for (const need of effectNeeds(prog, effect)) {
    let next = need;
    const subject = (param: string) => (param === "caller" ? caller : args[params.indexOf(param)] ?? NONE);
    if (need.param && need.level === 1) next = { ...need, key: `1:${idKey(subject(need.param))}` };
    if (need.param && need.level === 3) next = { ...need, key: `3:${need.name}:${idKey(subject(need.param))}` };
    if (seen.has(next.key)) continue;
    seen.add(next.key);
    needs.push(next);
  }
  return needs;
}

export function acquireSlots(
  slots: Map<string, Slot>,
  needs: QueueNeed[],
  opts: { cap: number; depth: number; time: bigint; forced: Set<string> },
): QueueNeed[] | "wait" | null {
  const ordered = [...needs].sort((a, b) => a.level - b.level || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
  for (const need of ordered) {
    if (opts.forced.has(need.name)) return null;
    const slot = slots.get(need.key) ?? emptySlot();
    if (slot.exclusive + slot.intents + slot.pin >= opts.cap) return null;
    const reentered = opts.depth > 1 && (slot.exclusive > 0 || slot.intents > 0);
    const blocked =
      !reentered &&
      ((need.mode === "exclusive" && (slot.exclusive > 0 || slot.intents > 0 || slot.pin > 0)) ||
        (need.mode === "intent" && (slot.exclusive > 0 || slot.pin > 0)));
    if (!blocked) continue;
    const waited = opts.time - (slot.since || opts.time);
    const wall = slot.wall ? Date.now() - slot.wall : 0;
    if (opts.depth > 1 || waited > 1000n || wall > 1000) return null;
    return "wait";
  }
  for (const need of ordered) {
    const slot = slots.get(need.key) ?? emptySlot();
    if (slot.exclusive === 0 && slot.intents === 0 && slot.pin === 0) {
      slot.since = opts.time;
      slot.wall = Date.now();
    }
    if (need.mode === "exclusive") slot.exclusive++;
    else slot.intents++;
    slots.set(need.key, slot);
  }
  return ordered;
}

export function releaseSlots(slots: Map<string, Slot>, needs: QueueNeed[]) {
  for (const need of needs) {
    const slot = slots.get(need.key);
    if (!slot) continue;
    if (need.mode === "exclusive") slot.exclusive = Math.max(0, slot.exclusive - 1);
    else slot.intents = Math.max(0, slot.intents - 1);
  }
}
