// The protocols as their specification says them (docs/spec/protocols.md): every route, every kind of frame of a
// window, every node and expression a window is sent, every route between nodes, the versions of MCP and its tools,
// and the limits, as the server, the window, and the tools hold them. What each does is held by the flows of the
// conformance suite.
import { describe, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { GATE_BYTES } from "../src/runtime/call/admit.ts";
import { OPERATOR_BYTES, WINDOW_FRAME_BYTES } from "../src/serve/body.ts";
import { CLUSTER_BYTES, CLUSTER_ROUTES, CLUSTER_SKEW_MS } from "../src/serve/cluster.ts";
import { SUPPORTED, TOOLS } from "../src/tools/mcp.ts";
import { ADDRESS_MAX, ROUTES, TRAIL_MAX } from "../src/wire/wire.ts";

const root = join(import.meta.dir, "..");
const spec = readFileSync(join(root, "docs/spec/protocols.md"), "utf8");
const source = (path: string) => readFileSync(join(root, path), "utf8");

// The first column of the table under a heading, each name in backticks, as it is written.
function column(heading: string): string[] {
  const from = spec.indexOf(heading);
  const table = spec.slice(spec.indexOf("| --- |", from), spec.indexOf("\n\n", spec.indexOf("| --- |", from)));
  return [...table.matchAll(/^\| ([^|]+) \|/gm)].flatMap((m) => [...m[1]!.matchAll(/`([^`]+)`/g)].map((n) => n[1]!));
}

// The kinds a piece of the source reads, each `kind === "..."` in it.
function kindsRead(text: string): string[] {
  return [...new Set([...text.matchAll(/kind === "(\w+)"/g)].map((m) => m[1]!))];
}

// The kinds a function of the source writes, each `case "..."` of its switch.
function cases(text: string, from: string, to: string): string[] {
  const body = text.slice(text.indexOf(from), text.indexOf(to, text.indexOf(from)));
  return [...body.matchAll(/case "(\w+)":/g)].map((m) => m[1]!);
}

const sorted = (xs: string[]) => [...new Set(xs)].sort();

describe("the protocols, as their specification says them", () => {
  test("the routes the server answers itself, and those of a cluster", () => {
    expect(sorted(column("## The routes").map((path) => path.split(" ").at(-1)!.replace(/\/<.*$/, "").replace(/\.\.\.$/, "")))).toEqual(sorted(Object.values(ROUTES)));
    expect(sorted(column("with nothing said of why"))).toEqual(sorted(Object.values(CLUSTER_ROUTES)));
  });

  test("every frame a window sends is one the server reads, and every one the server sends, one a window reads", () => {
    expect(sorted(column("### What a window sends"))).toEqual(sorted(kindsRead(source("src/serve/http.ts"))));
    expect(sorted(column("### What a window is sent"))).toEqual(sorted(kindsRead(source("src/client/socket.ts"))));
  });

  test("the nodes and the expressions a window is sent", () => {
    const wire = source("src/wire/wire.ts");
    expect(sorted(column("### The nodes of a screen"))).toEqual(sorted(cases(wire, "export function oneUi", "export function actionValue")));
    const kinds = column("An action is");
    expect(sorted(kinds)).toEqual(sorted(cases(wire, "export function exprValue", "export function valueToExpr")));
  });

  test("the versions of MCP, and its tools", () => {
    for (const version of SUPPORTED) expect(spec).toContain(`\`${version}\``);
    expect(sorted(column("the prompt is `write_program`. The tools:"))).toEqual(sorted(TOOLS.map((tool) => tool.name)));
  });

  test("the limits", () => {
    expect([WINDOW_FRAME_BYTES, OPERATOR_BYTES, GATE_BYTES, CLUSTER_BYTES, CLUSTER_SKEW_MS, ADDRESS_MAX, TRAIL_MAX]).toEqual([1 << 20, 1 << 20, 64 << 10, 256 << 20, 5 * 60_000, 2048, 64]);
    const limits = spec.slice(spec.indexOf("## Limits"));
    for (const said of ["| 1 MiB |", "| 64 KiB, and a key of 256 characters |", "| 256 MiB |", "| 5 minutes |", "| 2048 characters, and 64 |"]) expect(limits).toContain(said);
  });
});
