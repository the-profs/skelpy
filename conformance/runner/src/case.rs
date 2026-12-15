//! A case of the suite: a folder with the program's files and `case.toml`, which says what is run, in order, and what
//! each step must give. Every field a step does not name must be empty: a case says all that comes out.

use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The name of the file that makes a folder a case.
pub const FILE: &str = "case.toml";

/// A case, as `case.toml` writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// One sentence: what the case holds.
    pub about: String,
    /// What is run, in order.
    #[serde(rename = "step")]
    pub steps: Vec<Step>,
}

/// One run of `skelpy`, in the folder of the case, and what it must give.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    /// The arguments given to `skelpy`.
    pub run: Vec<String>,
    /// The folder of the case it runs in, as a command run in a program's folder is; the case's own when not said.
    pub cwd: Option<String>,
    /// What is written to its standard input; nothing when not said.
    pub stdin: Option<String>,
    /// Its exit code; 0 when not said.
    #[serde(default)]
    pub exit: i32,
    /// Its standard output, as text with placeholders.
    pub stdout: Option<String>,
    /// Its standard output, as JSON, whose texts may hold placeholders.
    pub stdout_json: Option<String>,
    /// Its standard error, as text with placeholders.
    pub stderr: Option<String>,
    /// Files of the folder after the step, each with what it holds, as text with placeholders.
    #[serde(default)]
    pub files: BTreeMap<String, String>,
    /// Files that must not be in the folder after the step.
    #[serde(default)]
    pub absent: Vec<String>,
    /// How long the step may take, in seconds; 60 when not said.
    pub timeout: Option<u64>,
}

impl Case {
    /// The case of a folder, or what is wrong with its `case.toml`.
    pub fn read(folder: &Path) -> Result<Case, String> {
        let path = folder.join(FILE);
        let text = std::fs::read_to_string(&path).map_err(|err| format!("{}: {err}", path.display()))?;
        let case: Case = toml::from_str(&text).map_err(|err| format!("{}: {err}", path.display()))?;
        if case.steps.is_empty() {
            return Err(format!("{}: a case has at least one step", path.display()));
        }
        for step in &case.steps {
            if step.stdout.is_some() && step.stdout_json.is_some() {
                return Err(format!("{}: a step says its output as text or as JSON, not both", path.display()));
            }
        }
        Ok(case)
    }
}

/// Every case under the paths given, each a folder with `case.toml`, in the order of their paths.
pub fn find(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    for path in paths {
        if !path.exists() {
            return Err(format!("{} is not there", path.display()));
        }
        walk(path, &mut found).map_err(|err| format!("{}: {err}", path.display()))?;
    }
    found.sort();
    found.dedup();
    Ok(found)
}

fn walk(folder: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    if folder.join(FILE).is_file() {
        found.push(folder.to_path_buf());
        return Ok(());
    }
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path.is_dir() {
            walk(&path, found)?;
        }
    }
    Ok(())
}
