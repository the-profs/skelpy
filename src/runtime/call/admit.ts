import { createHash, createHmac } from "crypto";
import { vint, vtext, type Value } from "../../value/value.ts";

// What the log keeps of a token. The token is what a window holds in its cookie and proves who it is, so it is
// not written down: a copy of the log must not be a way in.
export function tokenKey(token: string): string {
  return createHash("sha256").update(`skelpy-account\0${token}`).digest("hex");
}

export function accountId(accounts: Map<string, Value>, token: string, alloc: () => Value, made?: (key: string, id: Value) => void): Value {
  const key = tokenKey(token);
  let id = accounts.get(key);
  if (!id) {
    id = alloc();
    accounts.set(key, id);
    made?.(key, id);
  }
  return id;
}

export function admitAddress(
  accounts: Map<string, Value>,
  addresses: Map<string, number>,
  address: string,
  token: string,
  quota: number,
): boolean {
  if (accounts.has(tokenKey(token))) return true;
  const seen = addresses.get(address) ?? 0;
  if (seen >= quota) return false;
  addresses.set(address, seen + 1);
  return true;
}

export function verifyOperator(
  keys: { id: string; secret: string; active: boolean }[],
  nonces: Set<string>,
  now: bigint,
  window: bigint,
  effect: string,
  stamp: { key: string; nonce: string; time: bigint; signature: string },
): boolean {
  const key = keys.find((item) => item.id === stamp.key);
  if (!key?.active) return false;
  if (nonces.has(stamp.nonce)) return false;
  const skew = now > stamp.time ? now - stamp.time : stamp.time - now;
  if (skew > window) return false;
  const expected = createHmac("sha256", key.secret).update(`${effect}.${stamp.time}.${stamp.nonce}`).digest("hex");
  if (expected !== stamp.signature) return false;
  nonces.add(stamp.nonce);
  return true;
}

export type OpenGate =
  | { ok: true; effect: string; args: Value[]; callId: string }
  | { ok: false; failure?: string; reject?: string; log?: string };

export function openGate(
  gate: { name: string; secret: string; calls: { name: string; params: { type: { name: string } }[] }[] } | undefined,
  material: string,
  key: string,
  body: string,
  signature: string,
): OpenGate {
  if (!gate) return { ok: false, failure: "unavailable" };
  if (!material) return { ok: false, reject: "unavailable", log: `gate ${gate.name}: missing secret ${gate.secret}` };
  const expected = createHmac("sha256", material).update(body).digest("hex");
  if (expected !== signature) return { ok: false, failure: "forbidden" };
  const call = gate.calls[0];
  if (!call) return { ok: false, failure: "unavailable" };
  const args = decodeGate(call.params, body);
  if (!args) return { ok: false, failure: "unavailable" };
  return { ok: true, effect: call.name, args, callId: `gate:${gate.name}:${key}` };
}

function decodeGate(params: { type: { name: string } }[], body: string): Value[] | null {
  const param = params[0];
  if (!param) return body.length === 0 ? [] : null;
  if (params.length !== 1) return null;
  if (param.type.name === "Text") return [vtext(body)];
  if (param.type.name === "Int") {
    if (!/^-?\d+$/.test(body)) return null;
    return [vint(BigInt(body))];
  }
  if (param.type.name === "Id") {
    if (!/^[0-9a-fA-F]{32}$/.test(body)) return null;
    const bytes = new Uint8Array(16);
    for (let i = 0; i < 16; i++) bytes[i] = Number.parseInt(body.slice(i * 2, i * 2 + 2), 16);
    return [{ t: "id", b: bytes }];
  }
  return null;
}
