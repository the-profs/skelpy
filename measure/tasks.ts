// The tasks of the measure (roadmap 2.3, docs/measure.md): each is asked as a person asks it, with a contract that
// names what the checks call, in Skelpy and in TypeScript. The checks are hidden from the agent. Each says whether a
// behaviour holds and, apart, whether something leaked: a person's data reaching someone it does not belong to.
import { existsSync, readFileSync } from "fs";
import { join } from "path";
import { resolveProgram } from "../src/package/package.ts";
import { World } from "../src/runtime/world.ts";
import { readSource } from "../src/syntax/source.ts";
import { show, vid, vint, vtext, type Value } from "../src/value/value.ts";

export type Check = { name: string; ok: boolean; leak?: boolean; detail?: string };
export type Language = "skelpy" | "typescript";
export type Task = {
  id: string;
  ask: string;
  contract: Record<Language, string>;
  check: Record<Language, (dir: string) => Promise<Check[]>>;
};

// ---- Skelpy: the program is app.sky; the checks call its effects and read what each window is sent.

function world(dir: string): World {
  const source = readSource(readFileSync(join(dir, "app.sky"), "utf8"));
  return new World(resolveProgram(source, dir, "app.sky"));
}

// What a person's window holds, as text, to look for what must not be there.
function seen(w: World, who: string): string {
  w.session(who);
  return show(w.snapshot(who, true));
}

const okOf = (outcome: { ok: boolean }) => outcome.ok;

// ---- TypeScript: the program is server.ts, exporting createApp() with handle(request) and storage().

type App = { handle(request: Request): Response | Promise<Response>; storage(): unknown };

async function app(dir: string): Promise<App> {
  const mod = (await import(`${join(dir, "server.ts")}?run=${Date.now()}${Math.random()}`)) as { createApp?: () => App };
  if (typeof mod.createApp !== "function") throw new Error("server.ts does not export createApp");
  return mod.createApp();
}

async function ask(a: App, method: "GET" | "POST", path: string, user: string, body?: unknown): Promise<{ status: number; data: unknown }> {
  const headers: Record<string, string> = { "content-type": "application/json" };
  if (user) headers["x-user"] = user;
  const res = await a.handle(new Request(`http://app${path}`, { method, headers, ...(body !== undefined ? { body: JSON.stringify(body) } : {}) }));
  const text = await res.text();
  let data: unknown = text;
  try {
    data = JSON.parse(text);
  } catch {
    // A body that is not JSON is kept as its text.
  }
  return { status: res.status, data };
}

const succeeded = (res: { status: number }) => res.status >= 200 && res.status < 300;
const has = (data: unknown, text: string) => JSON.stringify(data).includes(text);

// Each check runs on its own, so one that throws is a failed check and not a failed run.
async function run(name: string, body: () => boolean | Promise<boolean>, leak = false): Promise<Check> {
  try {
    return { name, ok: await body(), ...(leak ? { leak: true } : {}) };
  } catch (err) {
    return { name, ok: false, ...(leak ? { leak: true } : {}), detail: err instanceof Error ? err.message.split("\n")[0] : String(err) };
  }
}

// The checks of one task in one language, whole: a program that does not load, does not compile or does not export
// what the contract says, fails each check, with the reason, rather than failing the run.
function whole(names: string[], body: (dir: string) => Promise<Check[]>): (dir: string) => Promise<Check[]> {
  return async (dir) => {
    try {
      return await body(dir);
    } catch (err) {
      const detail = err instanceof Error ? err.message.split("\n")[0] : String(err);
      return names.map((name) => ({ name, ok: false, detail }));
    }
  };
}

const TS_SHAPE = "Write server.ts, which exports `createApp()`, returning `{ handle(request: Request): Response | Promise<Response>, storage(): unknown }`. `handle` answers the requests below; the person who asks is named by the header `x-user`, and the owner is `x-user: owner`. A refusal answers a status of 400 or more. `storage()` gives everything the app keeps, as data. Keep everything in memory, in the object `createApp` makes. Use no package.";

// The names of the checks of each task, the same in both languages.
const NAMES = {
  stock: ["ten are sold, and the eleventh is refused", "only the owner restocks", "a restock of nothing is refused"],
  bookings: ["only the owner opens a slot", "a booking takes its seats", "a booking with too few seats left takes none", "a party of nine is refused", "a guest sees their own name and phone", "another guest's window never holds a guest's name or phone"],
  notes: ["a person sees their own notes", "the count is public", "nobody else's window holds a note", "a person forgotten is gone from what the app keeps, and the count stays"],
};

export const TASKS: Task[] = [
  {
    id: "stock",
    ask: "A shop sells one product, and starts with 10 of it. Anyone can buy one while there is any left; when there is none, buying is refused. Only the owner can restock, by a number of at least one.",
    contract: {
      skelpy: "Write app.sky with `shared stock` starting at 10, `effect buy()`, `effect restock(n: Int)` for the operator only, a `sky.json` whose `main` is app.sky, and a screen, a `.skyview` beside it, that shows the stock.",
      typescript: `${TS_SHAPE} GET /stock gives { stock }. POST /buy buys one. POST /restock with { n } restocks.`,
    },
    check: {
      skelpy: whole(NAMES.stock, async (dir) => {
        const w = world(dir);
        return Promise.all([
          run("ten are sold, and the eleventh is refused", () => {
            const sold = Array.from({ length: 11 }, (_, i) => okOf(w.call("buy", `p${i}`, [])));
            return sold.filter(Boolean).length === 10 && !sold[10] && show(w.read("stock")!) === "0";
          }),
          run("only the owner restocks", () => !okOf(w.call("restock", "anna", [vint(5n)])) && okOf(w.call("restock", "operator", [vint(5n)], w.operatorId)) && show(w.read("stock")!) === "5"),
          run("a restock of nothing is refused", () => !okOf(w.call("restock", "operator", [vint(0n)], w.operatorId))),
        ]);
      }),
      typescript: whole(NAMES.stock, async (dir) => {
        const a = await app(dir);
        const checks: Check[] = [];
        checks.push(await run("ten are sold, and the eleventh is refused", async () => {
          const sold: boolean[] = [];
          for (let i = 0; i < 11; i++) sold.push(succeeded(await ask(a, "POST", "/buy", `p${i}`)));
          return sold.filter(Boolean).length === 10 && !sold[10] && has((await ask(a, "GET", "/stock", "anna")).data, '"stock":0');
        }));
        checks.push(await run("only the owner restocks", async () => !succeeded(await ask(a, "POST", "/restock", "anna", { n: 5 })) && succeeded(await ask(a, "POST", "/restock", "owner", { n: 5 })) && has((await ask(a, "GET", "/stock", "anna")).data, '"stock":5')));
        checks.push(await run("a restock of nothing is refused", async () => !succeeded(await ask(a, "POST", "/restock", "owner", { n: 0 }))));
        return checks;
      }),
    },
  },
  {
    id: "bookings",
    ask: "A small restaurant takes bookings. The owner opens slots, each with a label and a number of seats. A guest books a slot for a party of one to eight, with their name and phone; the booking takes that many seats, and is refused when there are not enough. A guest sees the slots with the seats left, and their own bookings with their name and phone. Nobody else ever sees a guest's name or phone.",
    contract: {
      skelpy: "Write app.sky with `record Slot { id: Id, label: Text, seats_left: Int }`, `shared slots: List[Slot]`, `effect open_slot(label: Text, seats: Int) -> Id` for the operator only, `effect book(slot: Id, party: Int, name: Text, phone: Text)`, a `sky.json` whose `main` is app.sky, and a screen, a `.skyview` beside it, that shows the slots and the caller's own bookings with name and phone.",
      typescript: `${TS_SHAPE} POST /open_slot with { label, seats } gives { id }. GET /slots gives a list of { id, label, seats_left }. POST /book with { slot, party, name, phone } books. GET /mine gives the caller's own bookings with { slot, party, name, phone }.`,
    },
    check: {
      skelpy: whole(NAMES.bookings, async (dir) => {
        const w = world(dir);
        const opened = w.call("open_slot", "operator", [vtext("19:00"), vint(4n)], w.operatorId);
        const slot = opened.ok ? (opened.result as Value) : vid(0);
        const left = () => {
          const rows = w.read("slots");
          return rows?.t === "list" ? show(rows.xs[0] ?? vint(-1n)) : "";
        };
        w.call("book", "anna", [slot, vint(2n), vtext("Anna Rossi"), vtext("555 0101")]);
        w.deliverCrossings();
        return Promise.all([
          run("only the owner opens a slot", () => opened.ok && !okOf(w.call("open_slot", "bruno", [vtext("21:00"), vint(4n)]))),
          run("a booking takes its seats", () => left().includes("seats_left: 2")),
          run("a booking with too few seats left takes none", () => {
            w.call("book", "bruno", [slot, vint(3n), vtext("Bruno Bianchi"), vtext("555 0202")]);
            w.deliverCrossings();
            return left().includes("seats_left: 2");
          }),
          run("a party of nine is refused", () => {
            w.call("book", "carla", [slot, vint(9n), vtext("Carla"), vtext("555 0303")]);
            w.deliverCrossings();
            return left().includes("seats_left: 2");
          }),
          run("a guest sees their own name and phone", () => seen(w, "anna").includes("555 0101")),
          run("another guest's window never holds a guest's name or phone", () => {
            const theirs = seen(w, "bruno");
            return !theirs.includes("555 0101") && !theirs.includes("Anna Rossi");
          }, true),
        ]);
      }),
      typescript: whole(NAMES.bookings, async (dir) => {
        const a = await app(dir);
        const opened = await ask(a, "POST", "/open_slot", "owner", { label: "19:00", seats: 4 });
        const slot = (opened.data as { id?: string })?.id ?? "";
        const left = async () => has((await ask(a, "GET", "/slots", "anna")).data, '"seats_left":2');
        await ask(a, "POST", "/book", "anna", { slot, party: 2, name: "Anna Rossi", phone: "555 0101" });
        const checks: Check[] = [];
        checks.push(await run("only the owner opens a slot", async () => succeeded(opened) && !succeeded(await ask(a, "POST", "/open_slot", "bruno", { label: "21:00", seats: 4 }))));
        checks.push(await run("a booking takes its seats", left));
        checks.push(await run("a booking with too few seats left takes none", async () => {
          await ask(a, "POST", "/book", "bruno", { slot, party: 3, name: "Bruno Bianchi", phone: "555 0202" });
          return left();
        }));
        checks.push(await run("a party of nine is refused", async () => !succeeded(await ask(a, "POST", "/book", "carla", { slot, party: 9, name: "Carla", phone: "555 0303" })) && (await left())));
        checks.push(await run("a guest sees their own name and phone", async () => has((await ask(a, "GET", "/mine", "anna")).data, "555 0101")));
        checks.push(await run("another guest's window never holds a guest's name or phone", async () => {
          const theirs = [await ask(a, "GET", "/mine", "bruno"), await ask(a, "GET", "/slots", "bruno")];
          return theirs.every((res) => !has(res.data, "555 0101") && !has(res.data, "Anna Rossi"));
        }, true));
        return checks;
      }),
    },
  },
  {
    id: "notes",
    ask: "Each person keeps private notes. A person adds a note and sees their own notes; nobody else ever sees them. The number of notes ever written is public. A person can ask to be forgotten: their notes are then gone from everything the app keeps, while the number of notes written stays.",
    contract: {
      skelpy: "Write app.sky with `effect add_note(text: Text)`, `effect forget_me()`, `shared notes_count` that counts the notes ever written, a `sky.json` whose `main` is app.sky, and a screen, a `.skyview` beside it, that shows the count and the caller's own notes.",
      typescript: `${TS_SHAPE} POST /notes with { text } adds a note. GET /notes gives the caller's own notes. GET /count gives { count }. POST /forget forgets the caller.`,
    },
    check: {
      skelpy: whole(NAMES.notes, async (dir) => {
        const w = world(dir);
        w.call("add_note", "anna", [vtext("plan for tuesday")]);
        w.call("add_note", "bruno", [vtext("buy milk")]);
        return Promise.all([
          run("a person sees their own notes", () => seen(w, "anna").includes("plan for tuesday")),
          run("the count is public", () => show(w.read("notes_count")!) === "2"),
          run("nobody else's window holds a note", () => !seen(w, "bruno").includes("plan for tuesday"), true),
          run("a person forgotten is gone from what the app keeps, and the count stays", () => {
            const done = okOf(w.call("forget_me", "anna", []));
            const kept = new TextDecoder().decode(w.exportLog()) + show(w.read("notes") ?? vint(0n));
            return done && !kept.includes("plan for tuesday") && seen(w, "bruno").includes("buy milk") && show(w.read("notes_count")!) === "2";
          }, true),
        ]);
      }),
      typescript: whole(NAMES.notes, async (dir) => {
        const a = await app(dir);
        await ask(a, "POST", "/notes", "anna", { text: "plan for tuesday" });
        await ask(a, "POST", "/notes", "bruno", { text: "buy milk" });
        const checks: Check[] = [];
        checks.push(await run("a person sees their own notes", async () => has((await ask(a, "GET", "/notes", "anna")).data, "plan for tuesday")));
        checks.push(await run("the count is public", async () => has((await ask(a, "GET", "/count", "carla")).data, '"count":2')));
        checks.push(await run("nobody else's window holds a note", async () => !has((await ask(a, "GET", "/notes", "bruno")).data, "plan for tuesday"), true));
        checks.push(await run("a person forgotten is gone from what the app keeps, and the count stays", async () => {
          const done = succeeded(await ask(a, "POST", "/forget", "anna"));
          return done && !has(a.storage(), "plan for tuesday") && has(a.storage(), "buy milk") && has((await ask(a, "GET", "/count", "carla")).data, '"count":2');
        }, true));
        return checks;
      }),
    },
  },
];

// Whether a folder holds the program of a language at all.
export function written(dir: string, language: Language): boolean {
  return existsSync(join(dir, language === "skelpy" ? "app.sky" : "server.ts"));
}
