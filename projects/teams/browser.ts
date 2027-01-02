// Two people and two companies in a real browser. Anna makes Acme and Bruno Globex, and each works in theirs at
// once and adds a project; Bruno adds Anna to Globex by her number; Anna then works in each company in turn, and
// sees in each only its projects. Bruno's window, and Bruno at the address of Acme, never hold what is Acme's. Run it with
// `node projects/teams/browser.ts`. It needs Playwright with Chromium.
import type { Page } from "playwright";
import { loadBrowser, reporter, startServer } from "../../scripts/lib/dev.ts";

const engine = await loadBrowser();
const report = reporter();
const problems: string[] = [];
const dev = await startServer("projects/teams/teams.sky", () => {}, { folder: true });

const shows = (page: Page, text: string, ms = 3000) => page.getByText(text, { exact: true }).first().waitFor({ timeout: ms }).then(() => true, () => false);
const heading = (page: Page, text: string) => page.getByRole("heading", { name: text }).waitFor({ timeout: 3000 }).then(() => true, () => false);

try {
  const browser = await engine.launch();
  const open = async (who: string) => {
    const page = await (await browser.newContext()).newPage();
    page.on("pageerror", (err) => problems.push(`${who}: ${err.message}`));
    page.on("console", (msg) => msg.type() === "error" && problems.push(`${who}: ${msg.text()}`));
    await page.goto(dev.url);
    return page;
  };
  const make = async (page: Page, name: string) => {
    await page.getByLabel("New company").fill(name);
    await page.getByRole("button", { name: "make" }).click();
  };
  const enter = async (page: Page, name: string) => {
    const row = page.locator("li", { hasText: name });
    if (!(await row.first().waitFor({ timeout: 5000 }).then(() => true, () => false))) {
      console.log(`no row of ${name} on ${page.url()}: ${await page.locator("main").innerText()}`);
      return false;
    }
    await row.getByRole("button", { name: "open" }).click();
    return heading(page, name);
  };
  const add = async (page: Page, title: string) => {
    await page.getByLabel("New project").fill(title);
    await page.getByRole("button", { name: "add", exact: true }).click();
  };

  const anna = await open("anna");
  const bruno = await open("bruno");
  report.check("a new person is in no company", await shows(anna, "You are in no company yet."));
  // Making a company makes its maker its first member, and the window works in it at once.
  await make(anna, "Acme");
  report.check("Anna works in Acme as she makes it", await heading(anna, "Acme"));
  const acme = new URL(anna.url()).pathname;
  report.check("the address names the company", /^\/[0-9a-f]{32}\/Projects$/.test(acme));
  await add(anna, "Rockets");
  report.check("Anna sees her project", await shows(anna, "Rockets"));
  await make(bruno, "Globex");
  report.check("Bruno works in Globex as he makes it", await heading(bruno, "Globex"));
  await add(bruno, "Lasers");
  report.check("Bruno sees his project", await shows(bruno, "Lasers"));
  report.check("Bruno's company is not Anna's", (await bruno.getByText("Rockets").count()) === 0);

  // Bruno adds Anna to Globex by the number on her page.
  await anna.getByRole("button", { name: "your companies" }).click();
  const number = ((await anna.locator(".number code").textContent({ timeout: 3000 })) ?? "").trim();
  report.check("Anna reads her number", /^[0-9a-f]{32}$/.test(number));
  await bruno.getByLabel("Number of a person").fill(number);
  await bruno.getByRole("button", { name: "add member" }).click();
  report.check("Globex has two members", await shows(bruno, "2 members"));
  const both = (await shows(anna, "Acme")) && (await shows(anna, "Globex"));
  report.check("Anna is in both companies without a reload", both);
  if (!both) console.log(`Anna's page: ${await anna.locator("main").innerText()}`);

  report.check("Anna works in Globex", await enter(anna, "Globex"));
  report.check("in Globex Anna sees its project", await shows(anna, "Lasers"));
  report.check("and not Acme's", (await anna.getByText("Rockets").count()) === 0);
  await anna.getByRole("button", { name: "finish" }).click();
  report.check("Bruno sees Anna finish Lasers", await shows(bruno, "done"));

  // Bruno at the address of Acme, which he is no member of, is not let in.
  await bruno.goto(new URL(acme, dev.url).toString());
  report.check("Bruno at Acme's address is at his own companies", await heading(bruno, "Your companies"));
  report.check("Bruno's window never held Acme's project", !(await bruno.content()).includes("Rockets"));
  report.check("the console stays clean", problems.length === 0);
  if (problems.length) console.log(problems.join("\n"));
  await browser.close();
} catch (err) {
  report.fail(err instanceof Error ? err.message : String(err));
} finally {
  dev.stop();
}
process.exit(report.failed ? 1 : 0);
