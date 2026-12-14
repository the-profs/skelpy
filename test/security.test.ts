// What a program says of its own security (roadmap 6.2, docs/design/security.md), and what the server does that the
// Cyber Resilience Act asks a product to do, as reporting a call its rules refused.
import { describe, expect, test } from "bun:test";
import { createHmac } from "crypto";
import { World } from "../src/runtime/world.ts";
import { vint } from "../src/value/value.ts";
import { load, serveMoved } from "./helpers.ts";

describe("a running server", () => {
  test("says in its log a call that allow refused, the first of a minute at once and the others counted", () => {
    const world = new World(load(`shared n = 0\neffect add(k: Int) {\n  allow caller == operator\n  n <- n + k\n}\n`));
    world.startClock(() => BigInt(Date.now()));
    for (let i = 0; i < 3; i++) expect(world.call("add", "anna", [vint(1n)]).failure).toBe("forbidden");
    const refused = world.logs.filter((line) => line.startsWith("refused add"));
    expect(refused).toHaveLength(1);
    expect(refused[0]).toMatch(/^refused add: its allow does not hold for [0-9A-Z-]+$/);
    // A test, which runs no clock, says nothing.
    const quiet = new World(load(`shared n = 0\neffect add(k: Int) {\n  allow caller == operator\n  n <- n + k\n}\n`));
    quiet.call("add", "anna", [vint(1n)]);
    expect(quiet.logs.some((line) => line.startsWith("refused"))).toBe(false);
  });
});

describe("a gate", () => {
  test("is a door another system knocks at over HTTP, signed, once for each key", async () => {
    process.env.SKELPY_TEST_HOOK = "whsec_http";
    const server = serveMoved(`secret hook = env("SKELPY_TEST_HOOK")
gate payments secret hook key event: Text {
  paid(cents: Int)
}
shared total = 0
effect paid(cents: Int) {
  allow caller == payments
  if cents <= 0 {
    reject "nothing was paid"
  }
  total <- total + cents
}
`, { port: 0, hostname: "127.0.0.1" });
    try {
      const send = async (message: unknown, signature?: string, gate = "payments") => {
        const body = JSON.stringify(message);
        const res = await fetch(`http://127.0.0.1:${server.port}/gates/${gate}`, { method: "POST", body, headers: { "x-skelpy-signature": signature ?? createHmac("sha256", "whsec_http").update(body).digest("hex") } });
        return { status: res.status, body: (await res.json()) as Record<string, unknown> };
      };
      expect(await send({ key: "evt_1", call: "paid", args: ["250"] })).toEqual({ status: 200, body: { ok: true, result: "" } });
      // Sent again, as a sender does that heard no answer, it is the one taken.
      expect(await send({ key: "evt_1", call: "paid", args: ["250"] })).toEqual({ status: 200, body: { ok: true, duplicate: true } });
      expect((await send({ key: "evt_2", call: "paid", args: ["250"] }, "0".repeat(64))).status).toBe(403);
      expect(await send({ key: "evt_3", call: "paid", args: ["many"] })).toEqual({ status: 400, body: { ok: false, failure: 'cents is Int: "many" is not a whole number' } });
      expect(await send({ key: "evt_4", call: "paid", args: ["0"] })).toEqual({ status: 200, body: { ok: false, reject: "nothing was paid" } });
      expect((await send({ key: "evt_5", call: "paid", args: ["1"] }, undefined, "nowhere")).status).toBe(400);
      const big = await fetch(`http://127.0.0.1:${server.port}/gates/payments`, { method: "POST", body: "x".repeat(70_000) });
      expect(big.status).toBe(413);
    } finally {
      server.stop(true);
    }
  });
});
