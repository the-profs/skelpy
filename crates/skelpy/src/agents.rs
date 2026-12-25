//! `skelpy agents`: what an AI agent opened in a program's folder needs to write Skelpy, written into the folder and
//! matched to this version of skelpy. The same command rewrites it after an update; `--check` says whether it is
//! current, for CI. Each file is either skelpy's own, marked so, or the person's, in which skelpy writes only its own
//! part: a server in `.mcp.json`, a section of `AGENTS.md` between its markers.

use crate::End;
use crate::args::Parsed;
use skelpy_core::value::json::{Json, parse_json};
use std::path::Path;

const BEGIN: &str = "<!-- skelpy:begin -->";
const END: &str = "<!-- skelpy:end -->";
/// The skill is read by Codex and Cursor from .agents/skills, and by Claude Code from .claude/skills.
const SKILLS: [&str; 2] = [".agents/skills/skelpy/SKILL.md", ".claude/skills/skelpy/SKILL.md"];
/// The skill's metadata says skelpy wrote it, so a skill of the same name that someone else wrote is kept.
const MARK: &str = "generated-by: \"skelpy agents\"";
/// What AGENTS.md says, which an agent reads at every task: that there is a skill, and the few rules that hold of
/// every change.
const RULES: &str = include_str!("../../../docs/agents/agents.md");
/// What the skill says, which an agent reads when a task touches Skelpy: how to work, and what is unlike other
/// languages.
const SKILL: &str = include_str!("../../../docs/agents/skill.md");

fn agents_section(version: &str) -> String {
    format!(
        "{BEGIN}\n## Skelpy\n\n{}\n\nThis section is written by `skelpy agents`, which rewrites it after an update of skelpy; write your own notes outside it.\n{END}",
        RULES.trim_end().replace("{{version}}", version)
    )
}

fn skill(version: &str) -> String {
    SKILL.replace("{{version}}", version)
}

/// The skill without its header, as `skelpy mcp` gives it to an agent that has no files of the folder.
pub fn skill_text() -> String {
    let body = SKILL.splitn(3, "---\n").nth(2).unwrap_or(SKILL);
    body.trim().replace("{{version}}", skelpy_core::VERSION)
}

/// What each file should hold now, given what it holds: its text, or why it is kept as it is.
enum Wanted {
    Text(String),
    Kept(String),
}

fn wanted(file: &str, now: Option<&str>, version: &str) -> Wanted {
    if file == ".mcp.json" {
        let mut config: Vec<(String, Json)> = Vec::new();
        if let Some(now) = now {
            match parse_json(now) {
                Ok(Json::Object(fields)) => config = fields,
                Ok(_) => return Wanted::Kept(".mcp.json does not hold an object".into()),
                Err(why) => {
                    return Wanted::Kept(format!(
                        ".mcp.json is {why}, so skelpy does not write into it; add the server skelpy by hand"
                    ));
                }
            }
        }
        let server = Json::Object(vec![
            ("command".into(), Json::Text("skelpy".into())),
            ("args".into(), Json::List(vec![Json::Text("mcp".into())])),
        ]);
        let mut servers = match config.iter().find(|(name, _)| name == "mcpServers") {
            Some((_, Json::Object(servers))) => servers.clone(),
            _ => Vec::new(),
        };
        match servers.iter_mut().find(|(name, _)| name == "skelpy") {
            Some((_, held)) => *held = server,
            None => servers.push(("skelpy".into(), server)),
        }
        match config.iter_mut().find(|(name, _)| name == "mcpServers") {
            Some((_, held)) => *held = Json::Object(servers),
            None => config.push(("mcpServers".into(), Json::Object(servers))),
        }
        return Wanted::Text(format!("{}\n", Json::Object(config).pretty()));
    }
    if file == "AGENTS.md" {
        let section = agents_section(version);
        let Some(now) = now else { return Wanted::Text(format!("# Agents\n\n{section}\n")) };
        return match (now.find(BEGIN), now.find(END)) {
            (Some(begin), Some(end)) if end > begin => {
                Wanted::Text(format!("{}{section}{}", &now[..begin], &now[end + END.len()..]))
            }
            (None, None) => Wanted::Text(format!("{}\n\n{section}\n", now.trim_end())),
            _ => Wanted::Kept(
                "AGENTS.md holds one marker of skelpy's section and not the other; mend it, and run skelpy agents again"
                    .into(),
            ),
        };
    }
    // A skill: skelpy's own when it carries its mark, or when there is none yet.
    if now.is_some_and(|now| !now.contains(MARK)) {
        return Wanted::Kept(format!("{file} was not written by skelpy, so it is kept"));
    }
    Wanted::Text(skill(version))
}

/// Runs `skelpy agents`.
pub fn run(args: &Parsed) -> End {
    let given = args.pos.first().map_or(".", String::as_str);
    let folder = std::path::absolute(given).unwrap_or_else(|_| given.into());
    if !folder.is_dir() {
        return End::Failed(format!("no folder {}", folder.display()));
    }
    let check = args.has("--check");
    let mut stale = false;
    for file in [".mcp.json", "AGENTS.md", SKILLS[0], SKILLS[1]] {
        let path = file.split('/').fold(folder.clone(), |at, part| at.join(part));
        let now = std::fs::read_to_string(&path).ok().map(|text| text.replace("\r\n", "\n"));
        let text = match wanted(file, now.as_deref(), skelpy_core::VERSION) {
            Wanted::Kept(why) => {
                println!("kept: {why}");
                continue;
            }
            Wanted::Text(text) => text,
        };
        if now.as_deref() == Some(text.as_str()) {
            println!("{file}: current");
            continue;
        }
        if check {
            stale = true;
            println!("{file}: stale");
            continue;
        }
        let written = Path::new(&path)
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&path, text));
        if let Err(why) = written {
            return End::Failed(format!("{}: {why}", path.display()));
        }
        println!("{file}: written");
    }
    if stale {
        eprintln!("skelpy agents writes them for this version");
        return End::Code(1);
    }
    End::Code(0)
}
