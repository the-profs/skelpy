import { describe, expect, test } from "bun:test";
import { load, World } from "../src/runtime/world.ts";

// Every `sky` block of the documents is a program that compiles, and its tests pass. A block that is part of a
// program, such as one `after` line, is marked `sky fragment` and only read.
const documents = ["README.md", "docs/guide.md", "docs/reference.md"];

describe("the documents show programs that compile", () => {
  for (const document of documents) {
    test(document, async () => {
      const text = await Bun.file(new URL(`../${document}`, import.meta.url)).text();
      const blocks = [...text.matchAll(/^```sky( fragment)?\n([\s\S]*?)^```$/gm)];
      expect(blocks.length).toBeGreaterThan(0);
      const wrong: string[] = [];
      for (const block of blocks) {
        if (block[1]) continue;
        const line = text.slice(0, block.index).split("\n").length;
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
