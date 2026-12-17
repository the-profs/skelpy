// The tasks of the measure (roadmap 2.3, docs/measure.md), as `measure/tasks.json` writes them: each is asked as a
// person asks it, with a contract that names what the checks call, in Skelpy and in TypeScript, and the names of its
// checks, the same in both languages. The checks are hidden from the agent. Each says whether a behaviour holds and,
// apart, whether something leaked: a person's data reaching someone it does not belong to. The checks of Skelpy run the
// program as a world, in Rust (`measure/checks/`); those of TypeScript are here.
import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { pathToFileURL } from "node:url";

export type Check = { name: string; ok: boolean; leak?: boolean; detail?: string };
export type Language = "skelpy" | "typescript";
export type Task = {
  id: string;
  ask: string;
  contract: Record<Language, string>;
  checks: { name: string; leak?: boolean }[];
};
// What the checks of a language give of a folder: whether its program compiles, and each check.
export type Scored = { compiles: boolean; checks: Check[] };

const ROOT = join(import.meta.dirname, "..");
const written = JSON.parse(readFileSync(join(import.meta.dirname, "tasks.json"), "utf8")) as { typescript: string; tasks: Task[] };

// The contract of TypeScript starts with the shape every task's program has.
export const TASKS: Task[] = written.tasks.map((task) => ({ ...task, contract: { ...task.contract, typescript: `${written.typescript} ${task.contract.typescript}` } }));

// The command of the Rust build, which serves `skelpy mcp` to the agent, and the checks of Skelpy: each built with
// cargo, `cargo build --release -p skelpy -p skelpy-measure`, or named by SKELPY_BIN and SKELPY_MEASURE_BIN.
export function binary(name: "skelpy" | "skelpy-measure"): string {
  const named = process.env[name === "skelpy" ? "SKELPY_BIN" : "SKELPY_MEASURE_BIN"];
  const path = named ?? join(ROOT, "target", "release", `${name}${process.platform === "win32" ? ".exe" : ""}`);
  if (!existsSync(path)) throw new Error(`no ${path}: cargo build --release -p skelpy -p skelpy-measure builds it`);
  return path;
}

// What a command prints, run in a folder, and its exit code; a command that runs past a minute is stopped.
export function output(command: string, args: string[], cwd: string, env: NodeJS.ProcessEnv): Promise<{ code: number; text: string; error: string }> {
  return new Promise((done, failed) => {
    const child = spawn(command, args, { cwd, env, stdio: ["ignore", "pipe", "pipe"], timeout: 60_000 });
    let text = "";
    let error = "";
    child.stdout.setEncoding("utf8").on("data", (chunk: string) => (text += chunk));
    child.stderr.setEncoding("utf8").on("data", (chunk: string) => (error += chunk));
    child.on("error", failed);
    child.on("close", (code) => done({ code: code ?? 1, text, error }));
  });
}

// ---- Skelpy: the program is app.sky; the checks call its effects and read what each window is sent.

// Whether a program compiles, and its checks, which a program that does not compile does not run.
export async function checkSkelpy(task: Task, dir: string): Promise<Scored> {
  const ran = await output(binary("skelpy-measure"), [task.id, dir], dir, {});
  if (ran.code !== 0) throw new Error(`the checks of ${task.id} did not run: ${ran.error.trim()}`);
  return JSON.parse(ran.text) as Scored;
}

// ---- TypeScript: the program is server.ts, exporting createApp() with handle(request) and storage().

type App = { handle(request: Request): Response | Promise<Response>; storage(): unknown };

async function app(dir: string): Promise<App> {
  // Each load is a module of its own, so a program loaded again is the one on the disk now.
  const mod = (await import(`${pathToFileURL(join(dir, "server.ts")).href}?run=${Date.now()}${Math.random()}`)) as { createApp?: () => App };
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

// The bodies of the checks of a task, by their names, run in the order the task gives them on one program.
type Bodies = Record<string, () => Promise<boolean>>;

const BODIES: Record<string, (a: App) => Promise<Bodies>> = {
  async stock(a) {
    return {
      "ten are sold, and the eleventh is refused": async () => {
        const sold: boolean[] = [];
        for (let i = 0; i < 11; i++) sold.push(succeeded(await ask(a, "POST", "/buy", `p${i}`)));
        return sold.filter(Boolean).length === 10 && !sold[10] && has((await ask(a, "GET", "/stock", "anna")).data, '"stock":0');
      },
      "only the owner restocks": async () => !succeeded(await ask(a, "POST", "/restock", "anna", { n: 5 })) && succeeded(await ask(a, "POST", "/restock", "owner", { n: 5 })) && has((await ask(a, "GET", "/stock", "anna")).data, '"stock":5'),
      "a restock of nothing is refused": async () => !succeeded(await ask(a, "POST", "/restock", "owner", { n: 0 })),
    };
  },
  async bookings(a) {
    const opened = await ask(a, "POST", "/open_slot", "owner", { label: "19:00", seats: 4 });
    const slot = (opened.data as { id?: string })?.id ?? "";
    const left = async () => has((await ask(a, "GET", "/slots", "anna")).data, '"seats_left":2');
    await ask(a, "POST", "/book", "anna", { slot, party: 2, name: "Anna Rossi", phone: "555 0101" });
    return {
      "only the owner opens a slot": async () => succeeded(opened) && !succeeded(await ask(a, "POST", "/open_slot", "bruno", { label: "21:00", seats: 4 })),
      "a booking takes its seats": left,
      "a booking with too few seats left takes none": async () => {
        await ask(a, "POST", "/book", "bruno", { slot, party: 3, name: "Bruno Bianchi", phone: "555 0202" });
        return left();
      },
      "a party of nine is refused": async () => !succeeded(await ask(a, "POST", "/book", "carla", { slot, party: 9, name: "Carla", phone: "555 0303" })) && (await left()),
      "a guest sees their own name and phone": async () => has((await ask(a, "GET", "/mine", "anna")).data, "555 0101"),
      "another guest's window never holds a guest's name or phone": async () => {
        const theirs = [await ask(a, "GET", "/mine", "bruno"), await ask(a, "GET", "/slots", "bruno")];
        return theirs.every((res) => !has(res.data, "555 0101") && !has(res.data, "Anna Rossi"));
      },
    };
  },
  async notes(a) {
    await ask(a, "POST", "/notes", "anna", { text: "plan for tuesday" });
    await ask(a, "POST", "/notes", "bruno", { text: "buy milk" });
    return {
      "a person sees their own notes": async () => has((await ask(a, "GET", "/notes", "anna")).data, "plan for tuesday"),
      "the count is public": async () => has((await ask(a, "GET", "/count", "carla")).data, '"count":2'),
      "nobody else's window holds a note": async () => !has((await ask(a, "GET", "/notes", "bruno")).data, "plan for tuesday"),
      "a person forgotten is gone from what the app keeps, and the count stays": async () => {
        const done = succeeded(await ask(a, "POST", "/forget", "anna"));
        return done && !has(a.storage(), "plan for tuesday") && has(a.storage(), "buy milk") && has((await ask(a, "GET", "/count", "carla")).data, '"count":2');
      },
    };
  },
};

const reason = (err: unknown) => (err instanceof Error ? err.message.split("\n")[0]! : String(err));

// The checks of TypeScript, whole: a program that does not load, or does not export what the contract says, fails
// each check, with the reason; each check runs on its own, so one that throws is a failed check and not a failed run.
// Whether it compiles is the type checker's to say, and they run either way.
export async function checkTypescript(task: Task, dir: string): Promise<Check[]> {
  const leak = (name: string) => (task.checks.find((check) => check.name === name)?.leak ? { leak: true } : {});
  let bodies: Bodies;
  try {
    bodies = await BODIES[task.id]!(await app(dir));
  } catch (err) {
    return task.checks.map((check) => ({ name: check.name, ok: false, ...leak(check.name), detail: reason(err) }));
  }
  const checks: Check[] = [];
  for (const { name } of task.checks) {
    const body = bodies[name];
    try {
      if (!body) throw new Error(`the checks of ${task.id} have none named ${name}`);
      checks.push({ name, ok: await body(), ...leak(name) });
    } catch (err) {
      checks.push({ name, ok: false, ...leak(name), detail: reason(err) });
    }
  }
  return checks;
}

// Whether a folder holds the program of a language at all.
export function wrote(dir: string, language: Language): boolean {
  return existsSync(join(dir, language === "skelpy" ? "app.sky" : "server.ts"));
}
