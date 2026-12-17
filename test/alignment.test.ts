// What the documents say of the repository holds: each link and each path they name is there, each command and flag
// of skelpy is in the reference, each project is listed and checked, each bench and each check in a browser runs in
// CI, and each design says where it stands as the roadmap does. A document that has fallen behind the code fails
// here, so it is written again with the change that made it wrong, and not found wrong later.
import { describe, expect, test } from "bun:test";
import { existsSync, readdirSync, readFileSync, statSync } from "fs";
import { dirname, join, relative } from "path";
import manifest from "../package.json";
import { benches, browserChecks, NOT_PROGRAMS, PROGRAMS } from "../scripts/lib/checks.ts";

const root = join(import.meta.dir, "..");
const read = (path: string) => readFileSync(join(root, path), "utf8");

// Every Markdown file the repository holds, as git would list it: not the packages, the build, or what is ignored.
function documents(dir = root): string[] {
  const out: string[] = [];
  for (const name of readdirSync(dir)) {
    if (["node_modules", ".git", "dist", "release", "packages", "work"].includes(name) || name === "SKELPY.md") continue;
    const path = join(dir, name);
    if (statSync(path).isDirectory()) out.push(...documents(path));
    else if (name.endsWith(".md")) out.push(relative(root, path).split("\\").join("/"));
  }
  return out.sort();
}

// The anchor GitHub gives a heading: lower case, its punctuation gone, its spaces dashes.
function anchorOf(heading: string): string {
  return heading
    .trim()
    .toLowerCase()
    .replace(/[`*_]/g, "")
    .replace(/[^\p{L}\p{N} -]/gu, "")
    .replace(/ /g, "-");
}

function anchorsOf(text: string): Set<string> {
  const outsideCode = text.replace(/^```[\s\S]*?^```$/gm, "");
  return new Set([...outsideCode.matchAll(/^#{1,6} (.+)$/gm)].map((m) => anchorOf(m[1]!)));
}

// The text a document says, without its blocks of code, which show programs and not the repository.
const prose = (text: string) => text.replace(/^```[\s\S]*?^```$/gm, "");
// And without its code in a line, which may show a link as a program writes one.
const words = (text: string) => prose(text).replace(/`[^`\n]*`/g, "");

describe("the documents name what is there", () => {
  const all = documents();

  test("every document is found", () => {
    expect(all).toContain("README.md");
    expect(all).toContain("docs/reference.md");
  });

  test("every link to a file of the repository, and to a heading in one, is there", () => {
    const broken: string[] = [];
    for (const document of all) {
      const text = words(read(document));
      for (const match of text.matchAll(/\]\(([^)\s]+)\)/g)) {
        const target = match[1]!;
        if (/^[a-z]+:/i.test(target)) continue;
        const [file, anchor] = target.split("#") as [string, string | undefined];
        const path = file === "" ? document : join(dirname(document), decodeURIComponent(file)).split("\\").join("/");
        if (!existsSync(join(root, path))) {
          broken.push(`${document}: ${target}`);
          continue;
        }
        if (anchor && path.endsWith(".md") && !anchorsOf(read(path)).has(anchor)) broken.push(`${document}: ${target} (no such heading)`);
      }
    }
    expect(broken).toEqual([]);
  });

  test("every path of the repository a document names in code is there", () => {
    const missing: string[] = [];
    // The changelog is history: a path it names was there when it was written.
    for (const document of all.filter((name) => name !== "CHANGELOG.md")) {
      for (const match of prose(read(document)).matchAll(/`((?:src|test|bench|scripts|projects|examples|docs|measure|\.github)\/[^`\s]*)`/g)) {
        // A pattern, a placeholder, or a line of a file names no one file.
        const path = match[1]!.replace(/:\d+$/, "").replace(/[.,;:]$/, "");
        // What a run writes and git ignores is not in a checkout.
        if (/[*<>{}$]/.test(path) || path.startsWith("measure/work")) continue;
        if (!existsSync(join(root, path))) missing.push(`${document}: ${path}`);
      }
    }
    expect(missing).toEqual([]);
  });
});

describe("the reference says every command", () => {
  const reference = read("docs/reference.md");
  const block = /## Commands\n\n```\n([\s\S]*?)```/.exec(reference)![1]!;
  const cli = join(root, "src/serve/cli.ts");
  const help = (args: string[]) => new TextDecoder().decode(Bun.spawnSync([process.execPath, cli, ...args], { stdout: "pipe" }).stdout);
  const commands = [...help(["--help"]).matchAll(/^ {2}([a-z]+) /gm)].map((m) => m[1]!);

  test("each command of skelpy has its line in the reference, and the reference no other", () => {
    expect(commands.length).toBeGreaterThan(10);
    const listed = [...block.matchAll(/^skelpy ([a-z]+)/gm)].map((m) => m[1]!);
    expect(listed.sort()).toEqual([...commands].sort());
  });

  test("each flag of each command is in its line", async () => {
    const missing: string[] = [];
    const pages = await Promise.all(
      commands.map(async (name) => {
        const proc = Bun.spawn([process.execPath, cli, name, "--help"], { stdout: "pipe" });
        return [name, await new Response(proc.stdout).text()] as const;
      }),
    );
    for (const [name, page] of pages) {
      const line = new RegExp(`^skelpy ${name}\\b.*$`, "m").exec(block)?.[0] ?? "";
      for (const flag of page.matchAll(/^ {2}(--[a-z-]+)/gm)) if (!line.includes(flag[1]!)) missing.push(`${name} ${flag[1]}`);
    }
    expect(missing).toEqual([]);
  });
});

describe("what runs is what the documents list", () => {
  const ci = read(".github/workflows/ci.yml");

  test("each project has a README, is in the list of projects, and is checked in a browser in CI", () => {
    const list = read("projects/README.md");
    const wrong: string[] = [];
    for (const name of readdirSync(join(root, "projects"))) {
      if (!statSync(join(root, "projects", name)).isDirectory()) continue;
      if (!existsSync(join(root, "projects", name, "README.md"))) wrong.push(`${name} has no README`);
      if (!list.includes(`[\`${name}\`](${name})`)) wrong.push(`${name} is not in projects/README.md`);
      if (existsSync(join(root, "projects", name, "browser.ts")) && !browserChecks(root).includes(`projects/${name}/browser.ts`)) wrong.push(`${name}/browser.ts does not run in CI`);
    }
    expect(wrong).toEqual([]);
  });

  test("each example is in the README", () => {
    const readme = read("README.md");
    const missing = readdirSync(join(root, "examples")).filter((name) => !readme.includes(`examples/${name}`));
    expect(missing).toEqual([]);
  });

  test("the tests of every folder of programs run in CI and in the release", () => {
    // A folder of the repository that holds a program is one whose tests run, or one said not to hold programs.
    // What a build or an install writes, which git ignores, is not a folder of the repository.
    const built = ["node_modules", "target", "dist", "release"];
    const holding = readdirSync(root).filter((name) => !name.startsWith(".") && !built.includes(name) && statSync(join(root, name)).isDirectory() && skyUnder(join(root, name)));
    expect(holding.filter((name) => !PROGRAMS.includes(name) && !NOT_PROGRAMS.includes(name))).toEqual([]);
    const loop = `for folder in ${PROGRAMS.join(" ")}; do bun src/serve/cli.ts test $folder`;
    expect(ci.split(loop).length - 1).toBe(3);
    // The release runs them with its tool, on each system, from the same list.
    expect(read(".github/workflows/release.yml")).toContain("-p skelpy-release -- run");
    expect(read("scripts/release/src/main.rs")).toContain(`const PROGRAMS: [&str; ${PROGRAMS.length}] = [${PROGRAMS.map((folder) => `"${folder}"`).join(", ")}];`);
  });

  test("each test file is accounted for in the conformance suite", () => {
    const table = read("conformance/README.md").split("## What each test of the TypeScript build holds")[1] ?? "";
    const named = new Set([...table.matchAll(/`([a-z]+)`/g)].map((match) => match[1]));
    const files = readdirSync(join(root, "test")).filter((name) => name.endsWith(".test.ts")).map((name) => name.slice(0, -".test.ts".length));
    expect(files.filter((name) => !named.has(name))).toEqual([]);
  });

  test("each bench runs in CI", () => {
    expect(benches(root).length).toBeGreaterThan(5);
    expect(benches(root).filter((bench) => !ci.includes(`bun ${bench}`))).toEqual([]);
  });

  test("each check in a browser runs in CI, against each build", () => {
    // CI runs them all through the one script that finds them, once for the first build and once for the Rust build.
    expect(browserChecks(root).length).toBeGreaterThan(5);
    expect(read("scripts/browsers.ts")).toContain("browserChecks(root)");
    expect(ci.split("node scripts/browsers.ts").length - 1).toBe(2);
  });

  test("the scripts of package.json name files that are there", () => {
    const missing = Object.values(manifest.scripts).flatMap((script) => [...script.matchAll(/(?:^|\s)((?:src|scripts|examples|bench)\/\S+)/g)].map((m) => m[1]!)).filter((path) => !existsSync(join(root, path)));
    expect(missing).toEqual([]);
  });
});

describe("the designs and the roadmap agree", () => {
  const roadmap = read("docs/roadmap.md");

  test("each design says where it stands, and the roadmap links it", () => {
    const wrong: string[] = [];
    for (const name of readdirSync(join(root, "docs/design"))) {
      const text = read(`docs/design/${name}`);
      // A design is built, built in part, or designed, and says it first.
      const status = /^Status: (.+)$/m.exec(text)?.[1];
      if (!status || !/^(built in part|built|designed)\b/.test(status)) wrong.push(`${name} has no Status line that says built, built in part, or designed`);
      if (!roadmap.includes(`design/${name}`)) wrong.push(`${name} is not linked from the roadmap`);
    }
    expect(wrong).toEqual([]);
  });

  test("a design built on main is a step the roadmap says is built, and a step it says is designed is not built", () => {
    const wrong: string[] = [];
    // A step is the paragraph that starts with its number in bold.
    for (const [step] of roadmap.matchAll(/^\*\*\d+\.\d+ [^\n]*/gm)) {
      const linked = /\(design\/([a-z-]+\.md)\)/.exec(step)?.[1];
      if (!linked) continue;
      const status = /^Status: (.+)$/m.exec(read(`docs/design/${linked}`))?.[1] ?? "";
      const stepBuilt = /\*\* (Built|Released)\b/.test(step);
      const designBuilt = /^built/.test(status);
      if (stepBuilt !== designBuilt) wrong.push(`${linked}: the roadmap says ${stepBuilt ? "built" : "not built"}, the design "${status.slice(0, 60)}"`);
    }
    expect(wrong).toEqual([]);
  });
});

describe("the changelog and the version agree", () => {
  const changelog = read("CHANGELOG.md");

  test("work not in a tag is under Unreleased, and the latest release is the version of package.json", () => {
    expect(changelog).toContain("## [Unreleased]");
    const released = /^## \[(\d+\.\d+\.\d+)\]/m.exec(changelog)?.[1];
    expect(released).toBe(manifest.version);
  });
});

// Whether a folder holds a `.sky` file, at any depth.
function skyUnder(dir: string): boolean {
  return readdirSync(dir).some((name) => {
    const path = join(dir, name);
    return statSync(path).isDirectory() ? name !== "node_modules" && skyUnder(path) : name.endsWith(".sky");
  });
}
