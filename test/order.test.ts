import { expect, test } from "bun:test";
import { compareForSort, compareTexts } from "../src/value/order.ts";
import { vint, vtext, type Value } from "../src/value/value.ts";

const sorted = (xs: Value[], tags: string[] = []) => [...xs].sort((a, b) => compareForSort(a, b, tags));

test("a text sorts by its letters, without regard to case or accents, and then by its characters", () => {
  const words = ["cherry", "Éclair", "banana", "Banana", "apple", "eclair", "Zebra", "zèbre", ""];
  expect([...words].sort(compareTexts)).toEqual(["", "apple", "Banana", "banana", "cherry", "eclair", "Éclair", "Zebra", "zèbre"]);
});

test("characters beyond the first plane sort by their code points, as every build compares them", () => {
  // In UTF-16 the first is two units from 0xD800 and sorts before 0xFF5E; by code point it is after.
  expect(compareTexts("😀", "～")).toBe(1);
});

test("a number sorts by its value, an amount by its currency and then its value, and none before any value", () => {
  expect(sorted([vint(10), vint(-2), { t: "none" }, vint(3)])).toEqual([{ t: "none" }, vint(-2), vint(3), vint(10)]);
  const eur = (cents: bigint): Value => ({ t: "money", cents, cur: "EUR" });
  const chf = (cents: bigint): Value => ({ t: "money", cents, cur: "CHF" });
  expect(sorted([eur(5n), chf(9n), eur(-1n)])).toEqual([chf(9n), eur(-1n), eur(5n)]);
  expect(sorted([{ t: "some", v: vtext("b") }, vtext("a"), { t: "none" }])).toEqual([{ t: "none" }, vtext("a"), { t: "some", v: vtext("b") }]);
});

test("a tag sorts in the order its kind declares its tags", () => {
  const tag = (name: string): Value => ({ t: "tag", name });
  expect(sorted([tag("high"), tag("low"), tag("medium")], ["low", "medium", "high"])).toEqual([tag("low"), tag("medium"), tag("high")]);
});
