// `skelpy agents`: what an AI agent opened in a program's folder needs to write Skelpy, written into the folder and
// matched to this version of skelpy. The same command rewrites it after an update; `--check` says whether it is
// current, for CI. Each file is either skelpy's own, marked so, or the person's, in which skelpy writes only its
// own part: a server in `.mcp.json`, a section of `AGENTS.md` between its markers.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "fs";
import { dirname, join } from "path";
import { KINDS } from "../errors/kinds.ts";

const BEGIN = "<!-- skelpy:begin -->";
const END = "<!-- skelpy:end -->";
// The skill is read by Codex and Cursor from .agents/skills, and by Claude Code from .claude/skills.
const SKILLS = [".agents/skills/skelpy/SKILL.md", ".claude/skills/skelpy/SKILL.md"];
// The skill's metadata says skelpy wrote it, so a skill of the same name that someone else wrote is kept.
const MARK = `generated-by: "skelpy agents"`;

export type Written = { file: string; done: "written" | "current" | "kept" | "stale" };

// The rules every agent reads, in AGENTS.md and in the skill: few, and the ones that are not in other languages.
function rules(version: string): string {
  return `This folder holds a Skelpy program (skelpy ${version}). Skelpy is new, and you have likely seen little of it: do not write it from what other languages do.

- Read the documentation of this version before writing: through the skelpy MCP server (\`list_sections\`, then \`get_documentation\`), or in the reference and the guide that came with skelpy.
- After every change, check: the MCP tool \`check\`, or \`skelpy check <file.sky> --json\`. Fix every mistake. A mistake with a \`fix\` gives the edits the compiler is sure of: make them, or run \`skelpy check <file.sky> --fix\`. A mistake with a \`kind\` has a page: \`get_documentation errors/<kind>\`, or \`skelpy explain <kind>\`.
- Never make a mistake go away by weakening a rule: an \`allow\`, a view, a \`personal\` mark, a \`secret\`. The mistake is the language saying the program would leak or break; mend where the value goes.
- One effect changes one row. A change of two rows is a message: \`after 0.ms other(x) key k then done(k) else undo(k)\`.
- A program with screens is a folder: \`sky.json\` names its entry, the \`.sky\` files hold the data and the effects, and each screen or component is a \`.skyview\`, a \`<skelpy setup>\` and an HTML \`<template>\` (the reference's section on views).
- A screen shows rows only through a \`flow\` and a \`view\`. A personal value reaches only the window of its person.
- A program used by many companies keeps them apart with \`tenant Company members Member\`: the compiler adds to each row the company it belongs to and fills it, and an effect and a window read their company's rows only. Do not add a company field or filter by company by hand (the reference's section on organisations).
- Who may work on a row is a row of data: \`relation members of Project in memberships by project\`, and \`allow caller in project.members as Owner\` in an effect, a view, or a screen. An effect that reads it \`locks memberships\`. Do not repeat the membership test as a \`where\` or a \`for\`. A person of another organisation is a guest of a relation \`across tenants\`, let in only where an \`allow\` reads it (the reference's section on relations).
- Write tests in the program, \`test "..." { ... }\`, and run them: the MCP tool \`test\`, or \`skelpy test <file.sky>\`.
- Show the person what changed in the rules, not the code: the MCP tool \`map\` with \`diff_from\`, or \`skelpy map <file.sky> --diff <old.sky>\`. They review who may call each effect, what it changes, and who sees what.
- To know what a screen receives and may call, ask, do not guess: the MCP tool \`surface\`, or \`skelpy surface <file.sky> <Screen>\`; and \`why\`, or \`skelpy why\`, for how a value reaches a screen or which events made it.
- A program that runs is read through its server, never by opening its log: the MCP tools \`server_state\`, \`server_events\`, \`server_log\`, \`server_windows\`, and \`why\`. Its state changes only by an effect it has, with \`server_call\`, or by \`server_forget\`: the person is shown what the call does and says yes first. When they say no, stop; do not reach the same change another way. When no effect does what is needed, change the program, not its data.`;
}

function agentsSection(version: string): string {
  return `${BEGIN}
## Skelpy

${rules(version)}

This section is written by \`skelpy agents\`, which rewrites it after an update of skelpy; write your own notes outside it.
${END}`;
}

function skill(version: string): string {
  const kinds = KINDS.map((kind) => `\`${kind.code}\``).join(", ");
  return `---
name: skelpy
description: Write, change, check, and test programs in Skelpy, the language of .sky files, where the screens and the server are one program and the compiler checks who may see and change each value. Use when a task touches a .sky file, sky.json, or a Skelpy program.
metadata:
  skelpy: "${version}"
  ${MARK}
---

# Writing Skelpy

${rules(version)}

## The loop

1. Read the sections the task needs: \`list_sections\`, then \`get_documentation\` with their ids, such as \`reference/crossing\` or \`guide/personal-data\`.
2. Write the change.
3. Check, and make the edits each \`fix\` gives. Read the page of a mistake you do not understand: \`errors/<kind>\`. The kinds are ${kinds}.
4. Run the tests, and add one for what the change does.
5. Give the person the map of what changed in the rules.

Without the MCP server, the same is on the command line: \`skelpy check --json\`, \`skelpy check --fix\`, \`skelpy explain <kind>\`, \`skelpy test\`, \`skelpy map --diff\`.

## On a program that runs

The MCP server asks the server that holds the program's log on this machine, or the one \`skelpy mcp --remote <url>\` names, with the operator's key.

1. Read before you act: \`server_events\` and \`server_log\` for what happened, \`server_state\` for a value or a row as it is now, \`why\` for the events that made it, \`server_windows\` for who is on which screen. A person's value is never shown to you, and you do not need it.
2. Tell the person what you found, and which change would mend it.
3. A change of the state is a call of an effect the program has, \`server_call\`, as the operator; \`map\` says which effect changes what, and who may call it. A person is forgotten with \`server_forget\`. Each first asks the person, with what it will do; it runs only on their yes, once. Do not call it again after a no.
4. Read again, \`server_events\` and \`server_state\`, to see what the call did.
5. When no effect does it, the program changes: write the effect, check, test, and show the map; then \`skelpy check <file.sky> --log <file.sky>.log\` says whether the new version keeps all the log holds, and \`skelpy dev <file.sky> --take-over\`, or the built server with \`--take-over\`, takes the place of the one that runs without stopping it.

Without the MCP server, the same is on the command line, run by the operator: \`skelpy why\`, \`skelpy call\`, \`skelpy forget\`.
`;
}

const SERVER = { command: "skelpy", args: ["mcp"] };

// What each file should hold now, given what it holds, or null when it is not skelpy's to change.
function wanted(file: string, now: string | null, version: string): { text: string } | { kept: string } {
  if (file === ".mcp.json") {
    let config: { mcpServers?: Record<string, unknown> } & Record<string, unknown> = {};
    if (now !== null) {
      try {
        config = JSON.parse(now);
      } catch {
        return { kept: ".mcp.json is not JSON, so skelpy does not write into it; add the server skelpy by hand" };
      }
      if (typeof config !== "object" || config === null || Array.isArray(config)) return { kept: ".mcp.json does not hold an object" };
    }
    const servers = config.mcpServers && typeof config.mcpServers === "object" ? config.mcpServers : {};
    return { text: `${JSON.stringify({ ...config, mcpServers: { ...servers, skelpy: SERVER } }, null, 2)}\n` };
  }
  if (file === "AGENTS.md") {
    const section = agentsSection(version);
    if (now === null) return { text: `# Agents\n\n${section}\n` };
    const begin = now.indexOf(BEGIN);
    const end = now.indexOf(END);
    if (begin >= 0 && end > begin) return { text: `${now.slice(0, begin)}${section}${now.slice(end + END.length)}` };
    if (begin >= 0 || end >= 0) return { kept: "AGENTS.md holds one marker of skelpy's section and not the other; mend it, and run skelpy agents again" };
    return { text: `${now.trimEnd()}\n\n${section}\n` };
  }
  // A skill: skelpy's own when it carries its mark, or when there is none yet.
  if (now !== null && !now.includes(MARK)) return { kept: `${file} was not written by skelpy, so it is kept` };
  return { text: skill(version) };
}

export function writeAgents(folder: string, version: string, check = false): Written[] {
  const out: Written[] = [];
  for (const file of [".mcp.json", "AGENTS.md", ...SKILLS]) {
    const path = join(folder, ...file.split("/"));
    const now = existsSync(path) ? readFileSync(path, "utf8").replace(/\r\n/g, "\n") : null;
    const want = wanted(file, now, version);
    if ("kept" in want) {
      out.push({ file: want.kept, done: "kept" });
      continue;
    }
    if (now === want.text) {
      out.push({ file, done: "current" });
      continue;
    }
    if (check) {
      out.push({ file, done: "stale" });
      continue;
    }
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, want.text);
    out.push({ file, done: "written" });
  }
  return out;
}
