import { equal, type Value } from "../value/value.ts";
import { ROUTES } from "../wire/wire.ts";

// The address a window opens, how long it waits before it tries again, and which of the server's values it takes.
// None touches the page, so each can be tested.

// A page served over `https` opens `wss`, since a browser does not let it open `ws`.
export function socketUrl(where: { protocol: string; host: string }): string {
  return `${where.protocol === "https:" ? "wss" : "ws"}://${where.host}${ROUTES.live}`;
}

// The wait doubles with each failure, from 200 ms (600 ms on a slow link) up to 5 s, and a random part is added so
// that windows that lost the server together do not come back together.
export function reconnectDelay(failures: number, slow: boolean, random: () => number = Math.random): number {
  const base = slow ? 600 : 200;
  const wait = Math.min(base * 2 ** Math.min(failures, 10), 5000);
  return Math.round(wait + random() * base);
}

// Whether the window set a value since the one a patch says, which the server has not answered yet: the patch's is
// then older, and the window keeps its own. A patch answers the window's settings in the order it sent them, each
// with what it set, so one with a value the window sent answers it and every one before it.
export function ownNewer(unanswered: Map<string, Value[]>, key: string, value: Value): boolean {
  const sent = unanswered.get(key);
  if (!sent) return false;
  const at = sent.findIndex((one) => equal(one, value));
  if (at >= 0) sent.splice(0, at + 1);
  if (sent.length > 0) return true;
  unanswered.delete(key);
  return false;
}
