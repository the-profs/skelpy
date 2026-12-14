// What a program says of its own security (roadmap 6.2, docs/design/security.md), and what the server does that the
// Cyber Resilience Act asks a product to do, as reporting a call its rules refused.
import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { vint } from "../src/value/value.ts";
import { load } from "./helpers.ts";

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
