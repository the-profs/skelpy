// The browser's runtime the server of the build in Rust carries (crates/skelpy-server/runtime.js) is the client of
// this build as it is today: a change of the client writes it again, with `bun scripts/runtime.ts`.
import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { RUNTIME, runtimeText } from "../scripts/runtime.ts";

test("the runtime the build in Rust carries is current", async () => {
  const written = readFileSync(RUNTIME, "utf8");
  expect(written === (await runtimeText())).toBe(true);
}, 60_000);
