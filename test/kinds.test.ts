// Personal[T] and Replica[T] are kinds the type checker carries (roadmap 4.1): what is made from a person's value is
// theirs, through a let, an item, a pure declared anywhere, and a pure's parameter that says it.
import { describe, expect, test } from "bun:test";
import { load } from "../src/runtime/world.ts";
import { mistakesOf } from "./helpers.ts";

const base = `record Guest {
  id: Id
  personal name of id: Text
  seats: Int
}

shared guests: List[Guest] = []
shared last = ""

`;

const messages = (rest: string) => mistakesOf(() => load(`${base}${rest}\nscreen Page { text "x" }\n`)).map((mistake) => mistake.message.replace(/^\d+:\d+: /, ""));

describe("Personal[T]", () => {
  test("what is made from a person's value is theirs", () => {
    // Through a pure declared after the effect that calls it, which reads the field itself.
    expect(messages(`effect copy(g: Id) {\n  allow anyone\n  if guests[g] is some(found) {\n    last <- shout(found)\n  }\n}\npure shout(found: Guest) -> Text { found.name }`)).toEqual(["a personal value needs a personal field"]);
    // Through the items of a list made from it.
    expect(messages(`effect copy(g: Id) {\n  allow anyone\n  if guests[g] is some(found) {\n    for word in [found.name, "x"] limit 2 {\n      last <- word\n    }\n  }\n}`)).toEqual(["a personal value needs a personal field"]);
    // A pure that says its parameter is a person's gives a person's value.
    expect(messages(`effect copy(typed: Text) {\n  allow anyone\n  reject \"{initial(typed)}\"\n}\npure initial(n: Personal[Text]) -> Text { n }`)).toEqual(["a refusal cannot show a personal value"]);
    // declassify publishes what is no one's.
    expect(messages(`shared total = 0\neffect sum_up() locks guests {\n  allow caller == operator\n  if declassify(mean(guests) { g in g.name.length() }) is some(m) {\n    total <- m\n  }\n}`)).toEqual([]);
  });

  test("it is written only where it says whose it is", () => {
    expect(messages(`effect post(note: Personal[Text]) {\n  allow anyone\n}`)).toEqual(["note is a person's only as a parameter that names whose it is"]);
    expect(messages(`record Note {\n  id: Id\n  text: Personal[Text]\n}`)).toContain("text of Note is a person's only as a field that names whose it is");
    expect(messages(`shared kept: Personal[Text] = ""`)).toContain("kept is a person's only as a field that names whose it is");
  });
});
