// Run by `logs.ts` with a checkout of an old release: writes `app.sky.log` in the folder given, with that release's
// own `World` and log writer, as its server writes one, and the people's Ids in `people.json`. It reads only what every
// release since 0.1.0 has, so it stays the same however the code of today changes.
//
//   bun conformance/harvest/old-log.ts <checkout> <folder>
import { existsSync, writeFileSync } from "fs";
import { join } from "path";

const [checkout, out] = process.argv.slice(2);
if (!checkout || !out) throw new Error("usage: bun conformance/harvest/old-log.ts <checkout of a release> <folder>");
// The files as 0.2 laid them out, or as 0.1 did.
const laid = existsSync(join(checkout, "src/runtime/world.ts"))
  ? { world: "src/runtime/world.ts", disk: "src/log/disk.ts", value: "src/value/value.ts" }
  : { world: "src/runtime.ts", disk: "src/serve.ts", value: "src/value.ts" };
const { World, load } = await import(join(checkout, laid.world));
const { attachLog } = await import(join(checkout, laid.disk));
const { vtext } = await import(join(checkout, laid.value));
const world = new World(load(await Bun.file(join(out, "app.sky")).text()));
attachLog(world, join(out, "app.sky.log"));
const anna = world.session("anna");
const bruno = world.session("bruno");
for (let i = 0; i < 4; i++) world.call("bump", i % 2 ? "bruno" : "anna", []);
const note = world.call("write", "anna", [vtext("anna's note")]);
world.call("write", "bruno", [vtext("bruno's note")]);
if (!note.ok) throw new Error(`write: ${JSON.stringify(note)}`);
await world.afterCommit?.();
world.flush?.();
world.closeLog?.();
const hex = (id: { b: Uint8Array }) => [...id.b].map((byte) => byte.toString(16).padStart(2, "0")).join("");
writeFileSync(join(out, "people.json"), JSON.stringify({ anna: hex(anna), bruno: hex(bruno) }));
