// The screens side by side are the same screens (docs/compare.md): the people of each program do the same things in
// the windows of each side, and after each thing the windows of a side must show what those of the first side show,
// which is Skelpy's when every side is held: the same words in the same elements, the same address and name of the
// tab, the same fields, the same sentence over the page, and the focus on the same control.
//
//   node compare/pages/check.ts <program> <side>...     a side as compare/pages/sides.ts says it
//
// It ends with 1 when a side shows something else, or a window of any side met an error.
import type { Browser, Page } from "playwright";
import { loadBrowser } from "../../scripts/lib/dev.ts";
import { numberOf, open, press, problems, programs, sees, sidesOf } from "./sides.ts";
import type { Program, Side } from "./sides.ts";

// What a window shows. An id is whatever the side made it, and is not compared.
async function shown(page: Page): Promise<string> {
  const found = await page.evaluate(() => {
    const main = document.querySelector<HTMLElement>("#app main");
    const at = document.activeElement;
    return {
      tab: document.title,
      address: location.pathname,
      words: main?.innerText.replace(/\s+/g, " ").trim(),
      elements: [...(main?.querySelectorAll("*") ?? [])].map((one) => [one.tagName.toLowerCase(), ...one.classList].join(".")).join(" "),
      fields: [...(main?.querySelectorAll("input") ?? [])].map((one) => one.value),
      says: document.querySelector("#skelpy-says, #says")?.textContent ?? "",
      focus: at && at !== document.body ? `${at.tagName.toLowerCase()} ${at.textContent?.trim()}` : "",
    };
  });
  return JSON.stringify(found, null, 1).replace(/[0-9a-f]{8}-?[0-9a-f]{4}-?[0-9a-f]{4}-?[0-9a-f]{4}-?[0-9a-f]{12}/g, "<id>");
}

// The windows of a side after each thing its people did, by what was done.
type Seen = Map<string, string>;
type Told = (did: string, ...windows: Page[]) => Promise<void>;

async function booking(side: Side, browser: Browser, told: Told): Promise<void> {
  const [ada, bo, cy] = [await open(browser, side, "ada"), await open(browser, side, "bo"), await open(browser, side, "cy")];
  await told("the windows open on an evening with no slot", ada, bo);
  // The later slot is opened first, and the page lists the two by their labels.
  await side.operator("open_slot", "21:00", 6);
  await side.operator("open_slot", "19:00", 4);
  for (const page of [ada, bo, cy]) await sees(page, "19:00: 4 seats");
  await told("the operator opens two slots", ada, bo);

  await ada.getByLabel("Name").fill("Ada");
  await ada.getByLabel("Phone").fill("555 0101");
  await press(ada, "book");
  await sees(ada, "Ada: 2 guests, Confirmed");
  await sees(bo, "19:00: 2 seats");
  await told("Ada books two seats", ada, bo);
  await press(ada, "book");
  await sees(ada, "you already have a booking");
  await told("Ada books again and is refused", ada);

  await bo.getByLabel("Name").fill("Bo");
  await bo.getByLabel("Phone").fill("555 0102");
  await press(bo, "more");
  await sees(bo, "3 guests");
  await press(bo, "book");
  await sees(bo, "Bo: 3 guests, Declined");
  await told("Bo asks for three seats where two are left", ada, bo);

  for (let more = 0; more < 7; more++) await press(cy, "more");
  await press(cy, "fewer");
  await press(cy, "more");
  await sees(cy, "9 guests");
  await cy.getByLabel("Name").fill("Cy");
  await press(cy, "book", 1);
  await sees(cy, "a table seats one to eight");
  await told("Cy asks for nine seats", cy);
  await cy.locator("#skelpy-says, #says").click();
  await told("Cy presses what the page said", cy);

  await press(ada, "cancel");
  await sees(ada, "Ada: 2 guests, Cancelled");
  await sees(bo, "19:00: 4 seats");
  await told("Ada cancels", ada, bo);
  await press(ada, "cancel");
  await sees(ada, "nothing to cancel");
  await told("Ada cancels again and is refused", ada);
  await press(ada, "forget me");
  await ada.getByText("Ada: 2 guests").waitFor({ state: "detached", timeout: 5000 });
  await told("Ada asks to be forgotten", ada, bo);
}

async function teams(side: Side, browser: Browser, told: Told): Promise<void> {
  const [ada, bo] = [await open(browser, side, "ada"), await open(browser, side, "bo")];
  await told("the windows open with no company", ada, bo);
  await press(ada, "make");
  await sees(ada, "write the company's name");
  await told("Ada makes a company with no name", ada);
  await ada.getByLabel("New company").fill("Lanterns");
  await ada.getByLabel("New company").press("Enter");
  await told("Enter in the form sends nothing", ada);
  await press(ada, "make");
  await ada.getByRole("heading", { name: "Lanterns" }).waitFor();
  await told("Ada makes Lanterns and is in it", ada, bo);

  for (const title of ["Paper cranes", "Kites"]) {
    await ada.getByLabel("New project").fill(title);
    await press(ada, "add");
    await sees(ada, title);
  }
  await told("Ada adds two projects, listed by their titles", ada);
  await press(ada, "add");
  await sees(ada, "write the project's title");
  await told("Ada adds a project with no title", ada);

  await ada.getByLabel("Number of a person").fill("no number");
  await press(ada, "add member");
  await sees(ada, "a number is 32 letters and digits");
  await told("Ada adds what is no number", ada);
  await ada.getByLabel("Number of a person").fill((await numberOf(bo)).replaceAll("-", ""));
  await press(ada, "add member");
  await sees(ada, "2 members");
  await sees(bo, "Lanterns");
  await told("Ada adds Bo, whose page lists the company", ada, bo);

  await press(bo, "open");
  await bo.getByRole("heading", { name: "Lanterns" }).waitFor();
  await sees(bo, "Paper cranes");
  await told("Bo opens the company", bo);
  await press(bo, "finish");
  await sees(ada, "done");
  await sees(bo, "done");
  await told("Bo finishes the first project", ada, bo);

  await press(ada, "your companies");
  await ada.getByRole("heading", { name: "Your companies" }).waitFor();
  await sees(ada, "Lanterns");
  await told("Ada goes to her companies", ada);
  await ada.goBack();
  await ada.getByRole("heading", { name: "Lanterns" }).waitFor();
  await sees(ada, "Paper cranes");
  await told("Ada goes back in the browser", ada);
  await ada.goForward();
  await ada.getByRole("heading", { name: "Your companies" }).waitFor();
  await told("Ada goes forward in the browser", ada);
  await ada.reload();
  await ada.getByRole("heading", { name: "Your companies" }).waitFor();
  await sees(ada, "Lanterns");
  await told("Ada loads the page again", ada);
  await press(ada, "make");
  await sees(ada, "write the company's name");
  await press(ada, "open");
  await ada.getByRole("heading", { name: "Lanterns" }).waitFor();
  await told("Ada is told to write a name, and opens the company: what the page said is gone", ada);
}

async function courses(side: Side, browser: Browser, told: Told): Promise<void> {
  const [tea, ada, bo] = [await open(browser, side, "tea"), await open(browser, side, "ada"), await open(browser, side, "bo")];
  await told("the windows open with no course", tea, ada);
  const teacher = (await numberOf(tea)).replaceAll("-", "");
  // The later title is opened first, and the page lists the courses by their titles and the seats as they came.
  const origami = await side.operator("catalog.open_course", "Origami", teacher);
  await side.operator("seats.add_seats", origami, 1);
  const kites = await side.operator("catalog.open_course", "Kites", teacher);
  await side.operator("seats.add_seats", kites, 5);
  for (const page of [tea, ada, bo]) await sees(page, "Kites: 5 seats left");
  await told("the office opens two courses", tea, ada);

  await press(ada, "enrol", 1);
  await sees(ada, "write your name");
  await told("Ada enrols with no name", ada);
  await ada.getByLabel("Your name").fill("Ada");
  await press(ada, "enrol", 1);
  await sees(ada, "Ada: Admitted");
  await sees(tea, "1. Ada: Admitted");
  await sees(bo, "Origami: 0 seats left");
  await told("Ada enrols in Origami and takes its seat", tea, ada, bo);

  await bo.getByLabel("Your name").fill("Bo");
  await press(bo, "enrol", 1);
  await sees(bo, "Bo: Waiting");
  await sees(tea, "2. Bo: Waiting");
  await told("Bo enrols where no seat is left", tea, bo);

  await press(tea, "give 8");
  await sees(ada, "mark 8");
  await sees(tea, "marked 8");
  await told("the teacher marks Ada", tea, ada);
  await press(tea, "give 8", 1);
  await sees(tea, "only a student admitted is marked");
  await told("the teacher marks Bo, who waits", tea);

  await press(ada, "withdraw");
  await sees(ada, "Ada: Withdrawn");
  await sees(tea, "1. Ada: Withdrawn");
  await sees(tea, "2. Bo: Admitted");
  await sees(bo, "Bo: Admitted");
  await told("Ada withdraws and her seat passes to Bo", tea, ada, bo);
  await press(ada, "withdraw");
  await sees(ada, "already withdrawn");
  await told("Ada withdraws again and is refused", ada);

  await press(bo, "withdraw");
  await sees(bo, "Bo: Withdrawn");
  for (const page of [tea, ada, bo]) await sees(page, "Origami: 1 seats left");
  await told("Bo withdraws and the seat is back", tea, ada, bo);
  await press(bo, "forget me");
  await bo.getByText("Bo: Withdrawn").waitFor({ state: "detached", timeout: 5000 });
  await tea.getByText("2. Bo: Withdrawn").waitFor({ state: "detached", timeout: 5000 });
  await told("Bo asks to be forgotten", tea, bo);
}

const plays: Record<Program, (side: Side, browser: Browser, told: Told) => Promise<void>> = { booking, teams, courses };

const [program, ...words] = process.argv.slice(2) as [Program, ...string[]];
if (!programs.includes(program) || words.length < 2) {
  console.log("usage: node compare/pages/check.ts <booking | teams | courses> <side> <side>...");
  process.exit(2);
}
const engine = await loadBrowser();
const browser = await engine.launch();
const sides = sidesOf(words);
const seen: Seen[] = [];
let wrong = 0;
for (const side of sides) {
  const of: Seen = new Map();
  seen.push(of);
  try {
    await plays[program](side, browser, async (did, ...windows) => {
      // What the windows were waited for is there; what else the same change brings has a moment to come.
      await windows[0]!.waitForTimeout(250);
      of.set(did, (await Promise.all(windows.map(shown))).join("\n"));
    });
  } catch (err) {
    wrong += 1;
    console.log(`WRONG ${side.name} stops after "${[...of.keys()].pop() ?? "nothing"}": ${String(err).split("\n").slice(0, 3).join(" ")}`);
  }
}
await browser.close();

const [first, ...others] = seen as [Seen, ...Seen[]];
for (const [did, shows] of first) {
  const differ = others.flatMap((of, at) => (of.has(did) && of.get(did) !== shows ? [at + 1] : []));
  if (differ.length === 0) {
    console.log(`ok    ${did}`);
    continue;
  }
  wrong += 1;
  for (const at of differ) {
    const [ours, theirs] = [shows.split("\n"), others[at - 1]!.get(did)!.split("\n")];
    const line = ours.findIndex((one, n) => one !== theirs[n]);
    console.log(`WRONG ${did}: ${sides[at]!.name} shows\n        ${theirs[line]?.trim()}\n      where ${sides[0]!.name} shows\n        ${ours[line]?.trim()}`);
  }
}
for (const problem of problems) console.log(`WRONG ${problem}`);
if (wrong + problems.length > 0) {
  console.log(`the sides of ${program} do not show the same`);
  process.exit(1);
}
console.log(`${program}: ${first.size} things done, and ${sides.map((side) => side.name).join(", ")} show the same after each`);
