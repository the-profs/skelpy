// What the booking's own tests cannot say, since a test of the language delivers each message at once: the order in
// which the server delivers them. `bun test` runs it with the tests of the language.
import { expect, test } from "bun:test";
import { join } from "path";
import { load, World } from "../../src/runtime/world.ts";
import { field, vint, vtext, type Value } from "../../src/value/value.ts";

const read = () => Bun.file(join(import.meta.dir, "booking.sky")).text();

test("a confirm that finds the booking no longer pending gives the seats back", async () => {
  const world = new World(load(await read()));
  world.autoDeliver = false;
  const slot = (world.call("open_slot", "host", [vtext("19:00"), vint(4)], world.operatorId) as { result: Value }).result;
  const anna = world.session("anna");
  expect(world.call("request", "anna", [slot, vint(2), vtext("Anna"), vtext("555")]).ok).toBe(true);
  expect(world.step(world.outbox.toArray()[0]!)).toBe("done");
  const seats = () => {
    const slots = world.read("slots");
    return slots?.t === "list" ? field(slots.xs[0]!, "seats_left") : undefined;
  };
  expect(seats()).toEqual(vint(2));
  expect(world.call("decline", "clock", [anna], world.clockId).ok).toBe(true);
  expect(world.step(world.outbox.toArray()[0]!)).toBe("done");
  expect(seats()).toEqual(vint(4));
});
