import { describe, expect, test } from "bun:test";
import { World } from "../src/runtime/world.ts";
import { load } from "./helpers.ts";
import { mistakesOf, programOf, viewProgram } from "./helpers.ts";

// Every `sky` block of the documents is a program that compiles, and its tests pass. A block that is part of a
// program, such as one `after` line, is marked `sky fragment` and only read. One marked `sky wrong` shows a mistake,
// and does not compile. A `skyview` block is the views of the program of the `sky` block before it, its entry
// `app.sky`, each file after a line `<!-- path -->`.
const documents = ["README.md", "docs/guide.md", "docs/reference.md"];

describe("the documents show programs that compile", () => {
  for (const document of documents) {
    test(document, async () => {
      const text = await Bun.file(new URL(`../${document}`, import.meta.url)).text();
      const blocks = [...text.matchAll(/^```(sky|skyview)( fragment| wrong)?\n([\s\S]*?)^```$/gm)].map((m) => Object.assign([m[0], m[2], m[3]], { index: m.index, kind: m[1] }));
      let entry = "";
      expect(blocks.length).toBeGreaterThan(0);
      const wrong: string[] = [];
      for (const block of blocks) {
        if (block[1] === " fragment") continue;
        const line = text.slice(0, block.index).split("\n").length;
        if (block.kind === "skyview") {
          const found = mistakesOf(() => programOf(viewProgram(block[2]!, entry))).map((err) => err.message.split("\n")[0]);
          if (block[1] === " wrong" && found.length === 0) wrong.push(`${document}:${line}: a block marked wrong compiles`);
          if (block[1] !== " wrong" && found.length) wrong.push(`${document}:${line}: ${found.join("; ")}`);
          continue;
        }
        if (block[1] !== " wrong") entry = block[2]!;
        if (block[1] === " wrong") {
          let compiled = true;
          try {
            load(`${block[2]!}\nscreen Shown { text "x" }\n`);
          } catch {
            compiled = false;
          }
          if (compiled) wrong.push(`${document}:${line}: a block marked wrong compiles`);
          continue;
        }
        try {
          const failed = new World(load(block[2]!)).runTests();
          if (failed.length) wrong.push(`${document}:${line}: ${failed.join("; ")}`);
        } catch (err) {
          wrong.push(`${document}:${line}: ${(err as Error).message.split("\n")[0]}`);
        }
      }
      expect(wrong).toEqual([]);
    });
  }
});
