// Every script that drives a real browser, one after another, against the build `SKELPY_BIN` names, or the first build
// when it names none: what CI runs in each engine, for each build. It exits with 1 when any of them failed.
import { join } from "path";

const root = join(import.meta.dir, "..");

const SCRIPTS: [string, string][] = [
  ["Stock example, two windows", "scripts/browser.ts"],
  ["Signup example, a label and a hint", "scripts/field.ts"],
  ["Rooms example, a form", "scripts/form.ts"],
  ["Rooms example, an address for each screen", "scripts/address.ts"],
  ["Stock example behind an https proxy", "scripts/tls.ts"],
  ["Booking project, two guests", "projects/booking/browser.ts"],
  ["Courses project, a teacher and two students", "projects/courses/browser.ts"],
  ["Teams project, two companies and a person in both", "projects/teams/browser.ts"],
  ["Notes example, the keyboard and a dialog", "scripts/keys.ts"],
  ["One person on two devices, at /account", "scripts/account.ts"],
  ["Two nodes of a cluster, a window on each", "scripts/nodes.ts"],
  ["A new version that takes over, a window on it", "scripts/update.ts"],
  ["A program written as views", "scripts/views.ts"],
  ["Contrast, a focus that shows, and the focus on a screen the window comes to", "scripts/access.ts"],
  ["A widget, in its sandboxed frame", "scripts/widget.ts"],
];

const failed: string[] = [];
for (const [title, script] of SCRIPTS) {
  console.log(`\n== ${title} (${script})`);
  const run = Bun.spawn(["bun", join(root, script)], { stdout: "inherit", stderr: "inherit", env: process.env });
  if ((await run.exited) !== 0) failed.push(title);
}
console.log(failed.length ? `\n${failed.length} failed: ${failed.join("; ")}` : `\nall ${SCRIPTS.length} passed`);
process.exit(failed.length ? 1 : 0);
