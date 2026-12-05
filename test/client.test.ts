import { describe, expect, test } from "bun:test";
import { reconnectDelay, socketUrl } from "../src/client/net.ts";

describe("the address of a window and its wait", () => {
  test("a page on https opens wss, and a page on http opens ws", () => {
    expect(socketUrl({ protocol: "https:", host: "app.example" })).toBe("wss://app.example/live");
    expect(socketUrl({ protocol: "http:", host: "localhost:4173" })).toBe("ws://localhost:4173/live");
  });

  test("the wait doubles up to five seconds, and a slow link waits longer", () => {
    const none = () => 0;
    expect([0, 1, 2, 3, 4, 5, 20].map((n) => reconnectDelay(n, false, none))).toEqual([200, 400, 800, 1600, 3200, 5000, 5000]);
    expect(reconnectDelay(0, true, none)).toBe(600);
    expect(reconnectDelay(0, false, () => 0.999)).toBe(400);
  });

  test("windows that fail together do not come back together", () => {
    const delays = new Set(Array.from({ length: 20 }, () => reconnectDelay(3, false)));
    expect(delays.size).toBeGreaterThan(5);
  });
});
