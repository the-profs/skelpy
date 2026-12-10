// `note to author` in a view (roadmap 3.8): the field reaches the window of the person the row names, and every
// other window receives it empty.
import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { field, show, vtext, type Value } from "../src/value/value.ts";
import { mapText, programMap } from "../src/tools/map.ts";
import { mistakesOf } from "./helpers.ts";

const board = (view: string, extra = "") => `record Post {
  id: Id
  author: Id
  title: Text
  note: Text
  personal mood of author: Text
}

shared posts: List[Post] = []

${view}

flow all_posts(posts) as PostRow limit 20

effect post(title: Text, note: Text) {
  allow anyone
  posts[caller] <- Post { id: caller, author: caller, title: title, note: note, mood: "" }
}

${extra}

screen Board sees PostRow {
  for p in all_posts key p.id {
    if p.note is some(n) {
      text "{p.title}: {n}"
    } else {
      text "{p.title}"
    }
  }
}
`;

const row = `view PostRow(Post) {
  allow anyone
  id
  title
  note to author
}`;

const messages = (view: string, extra = "") => mistakesOf(() => load(board(view, extra))).map((mistake) => mistake.message.replace(/^([^:\s]+:)?\d+:\d+: /, ""));

const notes = (world: World, who: string): string[] => {
  const env = field(world.snapshot(who, true), "env")!;
  const rows = field(env, "all_posts");
  return rows?.t === "list" ? rows.xs.map((item: Value) => show(field(item, "note")!)) : [];
};

describe("a field that reaches only its owner", () => {
  test("the author's window gets it, and every other window an empty slot", () => {
    const world = new World(load(board(row)));
    world.session("anna");
    world.session("bob");
    expect(world.call("post", "anna", [vtext("hello"), vtext("draft for me")]).ok).toBe(true);
    expect(notes(world, "anna")).toEqual(["some(draft for me)"]);
    expect(notes(world, "bob")).toEqual([""]);
    // Not in the bytes bob receives either.
    expect(JSON.stringify(world.snapshot("bob", true), (_, v) => (typeof v === "bigint" ? String(v) : v))).not.toContain("draft for me");
  });

  test("the map says whose it is", () => {
    expect(mapText(programMap(load(board(row))))).toContain("title, note to author");
  });

  test("what does not compile", () => {
    expect(messages(row)).toEqual([]);
    expect(messages(row.replace("note to author", "note to title"))).toEqual(["note reaches the window of the person title names, an Id, and title is Text"]);
    expect(messages(row.replace("note to author", "note to writer"))).toEqual(["writer is not a field of Post"]);
    expect(messages(row.replace("note to author", "mood to author"))).toContain("mood is personal, and reaches only the window of author already");
    expect(messages(row, "flow by_note(posts) as PostRow limit 20 sort note")).toContain("note reaches only the window of author, and which rows a window gets, and their order, would tell the others something of it");
    expect(messages(row, `screen Count sees PostRow {\n  text "{count(all_posts) { p in p.note == some(\\"x\\") }}"\n}`)).toContain("note reaches only the window of author, and a count of all_posts would tell the window something of rows that are not its own");
  });
});

// A person's value shown to the person a field of its row names, for a purpose it is kept for: the reader of a
// letter reads its sender's name, which every other window receives sealed.
const letters = (view: string) => `purpose replying "Answering a letter: the sender's name, for whom it is written to"

record Letter {
  id: Id
  sender: Id
  reader: Id
  personal name of sender: Text for replying
}

shared letters: List[Letter] = []

${view}

flow all_letters(letters) as LetterRow limit 20

effect write(reader: Id, name: Text) for replying {
  allow anyone
  letters[caller] <- Letter { id: caller, sender: caller, reader: reader, name: name }
}

screen Box {
  for l in all_letters key l.id {
    text "{l.name}"
  }
}
`;

const letterRow = `view LetterRow(Letter) for replying {
  allow anyone
  id
  name to reader
}`;

describe("a person's value shown to the person a field names", () => {
  test("the sender and the reader read it, and every other window receives it sealed", () => {
    const world = new World(load(letters(letterRow)));
    world.session("anna");
    const bob = world.session("bob");
    world.session("carl");
    expect(world.call("write", "anna", [bob, vtext("Anna")]).ok).toBe(true);
    const names = (who: string) => {
      const rows = field(field(world.snapshot(who, true), "env")!, "all_letters");
      return rows?.t === "list" ? rows.xs.map((item: Value) => show(field(item, "name")!)) : [];
    };
    expect(names("anna")).toEqual(["Anna"]);
    expect(names("bob")).toEqual(["Anna"]);
    expect(names("carl")).toEqual([""]);
    expect(JSON.stringify(world.snapshot("carl", true), (_, v) => (typeof v === "bigint" ? String(v) : v))).not.toContain("Anna");
  });

  test("the map names the reader, and a value of no purpose is shown to no one else", () => {
    expect(mapText(programMap(load(letters(letterRow))))).toContain("Letter.name is personal data of sender, kept for replying, which forget clears; it reaches the person reader names, through flow all_letters; the person sender names, through flow all_letters, and no one else");
    const plain = letters(letterRow).replace("personal name of sender: Text for replying", "personal name of sender: Text").replace(" for replying {\n  allow anyone\n  id", " {\n  allow anyone\n  id").replace("effect write(reader: Id, name: Text) for replying", "effect write(reader: Id, name: Text)").replace('purpose replying "Answering a letter: the sender\'s name, for whom it is written to"\n', "");
    expect(mistakesOf(() => load(plain)).map((mistake) => mistake.reason)).toContain("name is personal data of sender, and is shown to the person reader names only for a purpose it is kept for");
    expect(mistakesOf(() => load(letters(letterRow.replace("name to reader", "name to sender")))).map((mistake) => mistake.reason)).toContain("name is personal, and reaches only the window of sender already");
  });
});
