import { describe, expect, test } from "bun:test";
import { ownNewer, reconnectDelay, socketUrl } from "../src/client/net.ts";
import type { Value } from "../src/value/value.ts";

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

describe("a value the window set", () => {
  const text = (s: string): Value => ({ t: "text", s });
  test("a patch with a value older than the window's own is not taken, and the patch of its last one is", () => {
    const unanswered = new Map<string, Value[]>([["draft", [text("a"), text("ab"), text("abc")]]]);
    expect(ownNewer(unanswered, "draft", text("a"))).toBe(true);
    // Said again, as when another patch carries what the server holds, it is still older.
    expect(ownNewer(unanswered, "draft", text("a"))).toBe(true);
    expect(ownNewer(unanswered, "draft", text("abc"))).toBe(false);
    expect(unanswered.has("draft")).toBe(false);
  });

  test("a value the window did not set is taken as the server says it", () => {
    expect(ownNewer(new Map(), "open", { t: "bool", v: false })).toBe(false);
  });
});
