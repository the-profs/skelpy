// `skelpy agents`: what an AI agent opened in a program's folder needs to write Skelpy, written into the folder and
// matched to this version of skelpy. The same command rewrites it after an update; `--check` says whether it is
// current, for CI. Each file is either skelpy's own, marked so, or the person's, in which skelpy writes only its
// own part: a server in `.mcp.json`, a section of `AGENTS.md` between its markers.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "fs";
import { dirname, join } from "path";
import { KINDS } from "../errors/kinds.ts";
import rulesText from "../../docs/agents/rules.md" with { type: "text" };
import skillText from "../../docs/agents/skill.md" with { type: "text" };

const BEGIN = "<!-- skelpy:begin -->";
const END = "<!-- skelpy:end -->";
// The skill is read by Codex and Cursor from .agents/skills, and by Claude Code from .claude/skills.
const SKILLS = [".agents/skills/skelpy/SKILL.md", ".claude/skills/skelpy/SKILL.md"];
// The skill's metadata says skelpy wrote it, so a skill of the same name that someone else wrote is kept.
const MARK = `generated-by: "skelpy agents"`;

export type Written = { file: string; done: "written" | "current" | "kept" | "stale" };

// The rules every agent reads, in AGENTS.md and in the skill: few, and the ones that are not in other languages. The
// texts are files both builds read, so each writes the same.
function rules(version: string): string {
  return rulesText.trimEnd().replaceAll("{{version}}", version);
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
  return skillText.replace("{{rules}}", () => rules(version)).replaceAll("{{version}}", version).replace("{{kinds}}", () => kinds);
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
