import { createHash, createHmac, timingSafeEqual } from "crypto";
import { encode } from "../../value/codec.ts";
import { wordsArgs } from "../../value/kind.ts";
import type { SType } from "../../syntax/expr.ts";
import { hexOf, idKey, type Value } from "../../value/value.ts";

// What the log keeps of a token. The token is what a window holds in its cookie and proves who it is, so it is
// not written down: a copy of the log must not be a way in.
export function tokenKey(token: string): string {
  return createHash("sha256").update(`skelpy-account\0${token}`).digest("hex");
}

// The person of a device, by the hash of its token: made when the device is new.
export function accountId(accounts: Map<string, Value>, key: string, alloc: () => Value, made?: (key: string, id: Value) => void): Value {
  let id = accounts.get(key);
  if (!id) {
    id = alloc();
    accounts.set(key, id);
    made?.(key, id);
  }
  return id;
}

// A quota is a rate: a bucket that holds `capacity` and fills again at that many an hour. A caller who used it
// up waits for it to fill, and nobody is shut out for good by what they did a week ago.
export type Bucket = { tokens: number; at: number };
export const QUOTA_WINDOW_MS = 3_600_000;

function filled(buckets: Map<string, Bucket>, key: string, capacity: number, now: number): number {
  const bucket = buckets.get(key);
  if (!bucket) return capacity;
  return Math.min(capacity, bucket.tokens + (Math.max(0, now - bucket.at) * capacity) / QUOTA_WINDOW_MS);
}

export function hasRoom(buckets: Map<string, Bucket>, key: string, cost: number, capacity: number, now: number): boolean {
  return filled(buckets, key, capacity, now) >= cost;
}

export function take(buckets: Map<string, Bucket>, key: string, cost: number, capacity: number, now: number): boolean {
  const tokens = filled(buckets, key, capacity, now);
  if (tokens < cost) return false;
  const left = tokens - cost;
  // A bucket that is full again says nothing, so it is not kept.
  if (left >= capacity) buckets.delete(key);
  else buckets.set(key, { tokens: left, at: now });
  return true;
}

// What an operator signs: the effect, its arguments, when, and a word used once. A stamp is good within
// `window` of the server's clock and not before the server started, so the words it has seen since cover every
// stamp it could take, and a word is not taken twice.
// What an operator's key signs: the effect, its arguments, when, a nonce, and, in a program with a tenant, the
// organisation the call runs in, so a stamp for one is not a stamp for another.
export function operatorText(effect: string, args: Value[], time: bigint, nonce: string, tenant?: Value): string {
  const digest = createHash("sha256").update(encode({ t: "list", xs: args })).digest("hex");
  return `${effect}.${digest}.${time}.${nonce}${tenant ? `.${idKey(tenant)}` : ""}`;
}

export function verifyOperator(
  keys: { id: string; secret: string; active: boolean }[],
  nonces: Map<string, bigint>,
  now: bigint,
  since: bigint,
  window: bigint,
  effect: string,
  args: Value[],
  stamp: { key: string; nonce: string; time: bigint; signature: string },
  tenant?: Value,
): boolean {
  const key = keys.find((item) => item.id === stamp.key);
  if (!key?.active || key.secret === "") return false;
  for (const [nonce, time] of nonces) if (now - time > window) nonces.delete(nonce);
  if (nonces.has(stamp.nonce)) return false;
  if (stamp.time < since) return false;
  const skew = now > stamp.time ? now - stamp.time : stamp.time - now;
  if (skew > window) return false;
  const expected = createHmac("sha256", key.secret).update(operatorText(effect, args, stamp.time, stamp.nonce, tenant)).digest();
  const given = Buffer.from(stamp.signature, "hex");
  if (given.length !== expected.length || !timingSafeEqual(given, expected)) return false;
  nonces.set(stamp.nonce, stamp.time);
  return true;
}

export type OpenGate =
  | { ok: true; effect: string; args: Value[]; key: string }
  | { ok: false; failure: "forbidden" | "unavailable"; log?: string; why?: string };

// The most a gate's message holds: a key, the effect it calls, and its arguments.
export const GATE_BYTES = 64 << 10;
const GATE_KEY_MAX = 256;

// A message of another system through a gate, `POST /gates/<gate>`: its body, JSON, `{ "key": "evt_1", "call":
// "paid", "args": ["..."] }`, signed whole with an HMAC-SHA256 under the gate's secret, in hex, which is compared in a
// time that does not depend on how much of it matches. The call is one the gate lists, and its arguments are read
// by their kinds, as `skelpy call` reads its words. A message not signed so is refused with nothing said of why.
export function openGate(
  gate: { name: string; secret: string; calls: { name: string; params: { name: string; type: SType; secret?: boolean }[] }[] } | undefined,
  material: string,
  body: string,
  signature: string,
): OpenGate {
  if (!gate) return { ok: false, failure: "unavailable", why: "no such gate" };
  if (!material) return { ok: false, failure: "unavailable", log: `gate ${gate.name}: missing secret ${gate.secret}`, why: "the gate is closed" };
  const expected = createHmac("sha256", material).update(body).digest();
  const given = /^[0-9a-f]{64}$/i.test(signature) ? Buffer.from(signature, "hex") : null;
  if (!given || !timingSafeEqual(expected, given)) return { ok: false, failure: "forbidden" };
  let message: unknown;
  try {
    message = JSON.parse(body);
  } catch {
    return { ok: false, failure: "unavailable", why: "the body is not JSON" };
  }
  const { key, call, args } = (message ?? {}) as { key?: unknown; call?: unknown; args?: unknown };
  if (typeof key !== "string" || key === "" || key.length > GATE_KEY_MAX) return { ok: false, failure: "unavailable", why: `key is a text of 1 to ${GATE_KEY_MAX} characters` };
  const listed = gate.calls.find((one) => one.name === call);
  if (!listed) return { ok: false, failure: "unavailable", why: `call is one of ${gate.calls.map((one) => one.name).join(", ")}` };
  if (!Array.isArray(args) || args.some((arg) => typeof arg !== "string")) return { ok: false, failure: "unavailable", why: "args is a list of texts, one for each argument" };
  const read = wordsArgs(listed.name, listed.params, args as string[]);
  if (typeof read === "string") return { ok: false, failure: "unavailable", why: read };
  return { ok: true, effect: listed.name, args: read, key };
}

// A token is 128 random bits, and what a window holds in its cookie.
export function newToken(): string {
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  return hexOf(bytes);
}

// A code that links a second device is typed by a person, so it has no letter that looks like another: 10 of
// 32 characters, which is 50 bits, shown as `ABCDE-FGHJK`. It lives five minutes and is used once.
const CODE_ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
export const CODE_LIFE_MS = 5 * 60_000;
export const CODES_PER_PERSON = 5;
export const JOIN_FAILURES = 10;
export const JOIN_WINDOW_MS = 10 * 60_000;

export function newCode(): string {
  const bytes = new Uint8Array(10);
  crypto.getRandomValues(bytes);
  const letters = [...bytes].map((b) => CODE_ALPHABET[b & 31]!).join("");
  return `${letters.slice(0, 5)}-${letters.slice(5)}`;
}

// What a person typed, as the code it means: upper case, no dash or space, and the letters that a code never
// has read as the digits they look like.
export function typedCode(text: string): string {
  return text.toUpperCase().replace(/[^0-9A-Z]/g, "").replace(/O/g, "0").replace(/[IL]/g, "1");
}

export function codeKey(code: string): string {
  return createHash("sha256").update(`skelpy-link\0${typedCode(code)}`).digest("hex");
}
