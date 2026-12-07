import { ROUTES } from "../wire/wire.ts";

// The address a window opens, and how long it waits before it tries again. Neither touches the page, so both can be tested.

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
