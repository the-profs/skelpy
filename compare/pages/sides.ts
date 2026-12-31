// The sides of the screens side by side (docs/compare.md): a program of projects/ as its Skelpy server draws it, and
// as the page of React, of Vue, and of Svelte that the program's port on Node.js serves. A side is a server at an
// address and how its operator calls it; what is done on one is done on the others by the same lines, since the four
// pages show the same controls by the same names.
import { spawnSync } from "node:child_process";
import type { Browser, Page } from "playwright";

export type Program = "booking" | "teams" | "courses";
export const programs: Program[] = ["booking", "teams", "courses"];

export type Side = {
  name: string;
  url: string;
  // An effect called as the operator, by the name the Skelpy program gives it, `catalog.open_course`: what it gave.
  operator: (effect: string, ...args: (string | number)[]) => Promise<string>;
};

// The operator of a Skelpy server is the server's own command, run on its data from this machine.
function commands(server: string, data: string): Side["operator"] {
  return async (effect, ...args) => {
    const ran = spawnSync(server, ["call", effect, ...args.map(String)], { encoding: "utf8", env: { ...process.env, SKELPY_DATA: data } });
    if (ran.status !== 0) throw new Error(`${effect}: ${ran.stderr.trim()}`);
    // `ok`, and what the effect gave on the line after.
    return ran.stdout.trim().replace(/^ok\s*/, "");
  };
}

// The operator of a port is a window that says the key the port was started with (compare/load/src/plain.rs). A port
// names an effect without its module.
function keyed(port: number, key: string): Side["operator"] {
  return (effect, ...args) =>
    new Promise((given, failed) => {
      const headers = { cookie: `device=${"0".repeat(31)}1`, "x-operator-key": key };
      const socket = new WebSocket(`ws://127.0.0.1:${port}/live`, { headers } as never);
      socket.addEventListener("open", () => socket.send(JSON.stringify({ id: 1, call: effect.split(".").pop(), args })));
      socket.addEventListener("error", () => failed(new Error(`${effect}: the port ${port} does not answer its operator`)));
      socket.addEventListener("message", (event) => {
        const said = JSON.parse(String(event.data));
        if (said.id !== 1) return;
        socket.close();
        if (said.ok === undefined) failed(new Error(`${effect}: ${said.reject ?? said.failure}`));
        else given(String(said.ok ?? ""));
      });
    });
}

// The sides the words of a command name: `skelpy:<port>:<server>:<data>`, the file of the built server and the
// folder of its data, and `<framework>:<port>:<key>`, the key the port that serves the page was started with.
export function sidesOf(words: string[]): Side[] {
  return words.map((word) => {
    const [name, port, ...operator] = word.split(":");
    const url = `http://127.0.0.1:${port}`;
    if (!name || !Number(port) || operator.length !== (name === "skelpy" ? 2 : 1)) {
      throw new Error(`${word} is no side: skelpy:<port>:<server>:<data>, or <framework>:<port>:<key>`);
    }
    if (name === "skelpy") return { name, url, operator: commands(operator[0]!, operator[1]!) };
    return { name, url, operator: keyed(Number(port), operator[0]!) };
  });
}

// What went wrong in a window that no line looked for: an error of the page, or one it wrote to the console.
export const problems: string[] = [];

// A window of a new device at a side, with its first screen drawn.
export async function open(browser: Browser, side: Side, who: string): Promise<Page> {
  const page = await (await browser.newContext()).newPage();
  page.on("pageerror", (err) => problems.push(`${side.name}, ${who}: ${err.message}`));
  page.on("console", (said) => said.type() === "error" && problems.push(`${side.name}, ${who}: ${said.text()}`));
  await page.goto(side.url);
  await page.locator("#app main").waitFor();
  return page;
}

// The number of the person of a window, as their page says it.
export async function numberOf(page: Page): Promise<string> {
  const said = await page.getByText("Your number:").innerText();
  return said.split(":")[1]!.trim();
}

// A window is waited at a text for five seconds, and the line that waits says what it waited for when it did not come.
export async function sees(page: Page, text: string | RegExp, ms = 5000): Promise<void> {
  await page.getByText(text).first().waitFor({ timeout: ms });
}

export const press = (page: Page, name: string, nth = 0) => page.getByRole("button", { name, exact: true }).nth(nth).click();
