// A teacher and two students in a real browser. The office opens a course for the teacher with one seat; Anna takes
// it, Bruno waits; Anna withdraws and the seat passes to Bruno in his window; the teacher marks Bruno. The teacher
// reads the names and the marks of the class, for teaching it; a student's window holds no other student's name. Run it with `bun projects/courses/browser.ts`. It needs Playwright with Chromium.
import { Database } from "bun:sqlite";
import { spawnSync } from "child_process";
import { readFileSync } from "fs";
import { dirname, join } from "path";
import type { Page } from "playwright";
import { loadBrowser, reporter, startDev } from "../../scripts/lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const cli = new URL("../../src/serve/cli.ts", import.meta.url).pathname;
const call = (copy: string, ...args: string[]) => {
  const out = spawnSync("bun", [cli, "call", args[0]!, copy, ...args.slice(1)], { encoding: "utf8", env: { ...process.env, COURSES_DB: "registry.db" } });
  if (out.status !== 0) throw new Error(`${args[0]} failed: ${out.stderr}`);
  return out.stdout.trim().split("\n").at(-1)!;
};
// The registry is the school's database: made here from registry.sql, as its owner would.
const dev = await startDev("projects/courses/courses.sky", (copy) => {
  const db = new Database(join(dirname(copy), "registry.db"), { create: true });
  db.exec(readFileSync(join(dirname(copy), "registry.sql"), "utf8"));
  db.close();
}, { folder: true, env: { COURSES_DB: "registry.db" } });
const copy = join(dev.dir, "courses.sky");

const shows = (page: Page, text: string, ms = 3000) => page.getByText(text).first().waitFor({ timeout: ms }).then(() => true, () => false);

try {
  const browser = await engine.launch();
  const open = async (who: string) => {
    const page = await (await browser.newContext()).newPage();
    page.on("pageerror", (err) => problems.push(`${who}: ${err.message}`));
    page.on("console", (msg) => msg.type() === "error" && problems.push(`${who}: ${msg.text()}`));
    await page.goto(dev.url);
    return page;
  };
  const teacher = await open("teacher");
  const number = ((await teacher.getByText(/^Your number: /).textContent({ timeout: 3000 })) ?? "").replace("Your number: ", "").trim();
  report.check("the teacher reads the number to give the office", /^[0-9a-f]{32}$/.test(number));
  // The office opens the course with the teacher's number, through the server that runs it.
  const course = call(copy, "catalog.open_course", "Spanish A1", number);
  call(copy, "seats.add_seats", course, "1");
  const anna = await open("anna");
  const bruno = await open("bruno");
  report.check("each window lists the course and its seat", (await shows(anna, "Spanish A1")) && (await shows(bruno, "1 seats left")));
  // The seats are shown with the title of their course, read from a copy of the catalog.
  report.check("the seats of a course are shown with its title", await shows(bruno, "Spanish A1: 1 seats left"));

  const enrol = async (page: Page, name: string) => {
    await page.getByLabel("Your name").fill(name);
    await page.getByRole("button", { name: "enrol" }).first().click();
  };
  await enrol(anna, "Anna");
  report.check("Anna is admitted", await shows(anna, "Anna: Admitted"));
  report.check("Bruno sees the seat go without a reload", await shows(bruno, "0 seats left"));
  await enrol(bruno, "Bruno");
  report.check("Bruno waits", await shows(bruno, "Bruno: Waiting"));
  report.check("the teacher sees the two students of the class by name", (await shows(teacher, "1. Anna: Admitted")) && (await shows(teacher, "2. Bruno: Waiting")));

  await anna.getByRole("button", { name: "withdraw" }).click();
  report.check("Anna's place is withdrawn", await shows(anna, "Anna: Withdrawn"));
  report.check("the seat passes to Bruno in his window", await shows(bruno, "Bruno: Admitted"));
  report.check("the seat count stays at none left", await shows(anna, "0 seats left"));

  await teacher.getByRole("button", { name: "give 8" }).nth(1).click();
  report.check("Bruno sees his mark", await shows(bruno, "mark 8"));
  report.check("the teacher sees the mark given", await shows(teacher, "marked 8"));
  const listed = call(copy, "enrolments.registrations", course);
  report.check("the registry holds Bruno's place and not Anna's, and no name", listed.split("enrolment:").length === 2 && !listed.includes("Bruno") && !listed.includes("Anna"));

  const pages = { anna: await anna.content(), bruno: await bruno.content(), teacher: await teacher.content() };
  report.check("Bruno's window never held Anna's name", !pages.bruno.includes("Anna"));
  report.check("Anna's window never held Bruno's name or mark", !pages.anna.includes("Bruno") && !pages.anna.includes("mark 8"));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
