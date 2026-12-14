// What a person says yes to before an agent changes a running server (roadmap 6.3, docs/design/operate.md). The tool
// asks through the protocol's request for input and gives a state with it, which the client sends back unchanged with
// the answer. The state is signed with a key of this process, so a client cannot make one; it names the call it was
// given for and what the person was shown, it lives five minutes, and it is taken once.
import { createHash, createHmac, randomBytes, timingSafeEqual } from "crypto";

// How long a person has to answer.
export const CONFIRM_MS = 5 * 60_000;

// Why a state is not taken: made by someone else, too old, given for another call, or taken before.
export type Refused = "forged" | "stale" | "other" | "used";
// A state is taken, or the person was shown something the call no longer says, and is asked again.
export type Redeemed = { ok: true } | { ok: false; why: Refused | "changed" };

type Payload = { call: string; seen: string; nonce: string; until: number };

const digest = (text: string) => createHash("sha256").update(text).digest("base64url");

export class Confirmations {
  private readonly key = randomBytes(32);
  // The states taken, until they would be too old anyway.
  private readonly taken = new Map<string, number>();

  constructor(private readonly now: () => number = Date.now) {}

  // The state given with a question: `call` names the call, as the tool and its arguments; `seen` is what the person
  // is shown.
  issue(call: string, seen: string): string {
    const payload: Payload = { call: digest(call), seen: digest(seen), nonce: randomBytes(16).toString("base64url"), until: this.now() + CONFIRM_MS };
    const body = Buffer.from(JSON.stringify(payload)).toString("base64url");
    return `${body}.${this.sign(body)}`;
  }

  // A state the client sent back with the person's answer, for the call it comes with. Taken only when all of it holds.
  redeem(state: string, call: string, seen: string): Redeemed {
    const [body, signature, extra] = state.split(".");
    if (!body || !signature || extra !== undefined) return { ok: false, why: "forged" };
    const expected = Buffer.from(this.sign(body));
    const given = Buffer.from(signature);
    if (expected.length !== given.length || !timingSafeEqual(expected, given)) return { ok: false, why: "forged" };
    const payload = JSON.parse(Buffer.from(body, "base64url").toString()) as Payload;
    const now = this.now();
    for (const [nonce, until] of this.taken) if (until < now) this.taken.delete(nonce);
    if (payload.until < now) return { ok: false, why: "stale" };
    if (payload.call !== digest(call)) return { ok: false, why: "other" };
    if (this.taken.has(payload.nonce)) return { ok: false, why: "used" };
    if (payload.seen !== digest(seen)) return { ok: false, why: "changed" };
    this.taken.set(payload.nonce, payload.until);
    return { ok: true };
  }

  private sign(body: string): string {
    return createHmac("sha256", this.key).update(body).digest("base64url");
  }
}

// The arguments of a call as one text, the same for the same arguments in any order.
export function callKey(tool: string, args: { [key: string]: unknown }): string {
  const canon = (value: unknown): unknown =>
    Array.isArray(value) ? value.map(canon) : value && typeof value === "object" ? Object.fromEntries(Object.keys(value).sort().map((key) => [key, canon((value as Record<string, unknown>)[key])])) : value;
  return JSON.stringify([tool, canon(args)]);
}
