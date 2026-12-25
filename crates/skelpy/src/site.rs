//! What a command of the operator is of: a program and where its data is. `skelpy` names the program by its file, whose
//! log is beside it, or in the folder `--data` names, where a server that was built from it keeps one; a built server
//! carries its program, and has the same commands of its own log (docs/reference.md#commands).

use crate::args::Parsed;
use crate::check::{compiled, entry_given, folder_of};
use crate::{End, operate, person, status, why};
use skelpy_core::check::program::Program;
use skelpy_runtime::log::before::before_of;
use skelpy_runtime::world::World;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The commands of the operator, which `run` runs.
pub const OPERATED: [&str; 8] = ["call", "copy", "forget", "operator", "person", "restore", "status", "why"];

/// A program, and where its data is.
pub struct Site {
    pub prog: Arc<Program>,
    /// The program as it is named: by its file, or by the name of the server that carries it.
    pub name: String,
    /// Its log.
    pub log: String,
    /// The folder of its data, where a file of SQLite and the operator's keys are.
    pub data: PathBuf,
    /// Whether a built server carries it.
    pub built: bool,
    /// The folder of its data, when the command names it.
    pub at: Option<String>,
}

impl Site {
    /// The program that a command is of, with its log beside it, or in the folder of a built server's data.
    ///
    /// # Errors
    /// No program there, or one that does not compile, whose mistakes are said.
    pub fn of(args: &Parsed) -> Result<Site, End> {
        let file = entry_given(args).map_err(End::Failed)?;
        let data = args.value("--data");
        let prog = Arc::new(compiled(&file, false)?);
        let at = data.map(str::to_string);
        let (log, data) = match data {
            Some(data) => {
                let name = Path::new(&file).file_name().unwrap_or_default().to_string_lossy();
                (log_in(Path::new(data), &name), PathBuf::from(data))
            }
            None => (format!("{file}.log"), folder_of(&file)),
        };
        Ok(Site { prog, name: file, log, data, built: false, at })
    }

    /// A command as it is written of this program, by its name and its words: `skelpy` with the program's file first, or
    /// the built server, which is of its own.
    pub fn command(&self, name: &str, words: &str) -> String {
        let at = self.at.as_ref().map(|at| format!(" --data {at}")).unwrap_or_default();
        if self.built {
            format!("{} {name} {words}{at}", self.name)
        } else {
            format!("skelpy {name} {} {words}{at}", self.name)
        }
    }

    /// That there is a log.
    ///
    /// # Errors
    /// None there: nothing was written yet, or it is in another folder.
    pub fn has_log(&self) -> Result<(), End> {
        if Path::new(&self.log).exists() {
            return Ok(());
        }
        let elsewhere = if self.built {
            "--data <folder>, or SKELPY_DATA, says where it is"
        } else {
            "a built server keeps its own, in the folder --data names"
        };
        Err(End::Failed(format!("{} is not there: the program has no events yet, or {elsewhere}", self.log)))
    }
}

/// The log of a program in a folder of data: `app.sky.log`, by the name of its file.
pub fn log_in(data: &Path, file: &str) -> String {
    data.join(format!("{file}.log")).to_string_lossy().into_owned()
}

/// Why a log is refused, and with it, when the program that refuses it reads what the log was before another version
/// wrote in it, that this is there to go back to.
pub fn refused(prog: &Arc<Program>, log: &str, mut why: Vec<String>) -> Vec<String> {
    let before = before_of(Path::new(log));
    if before.is_dir()
        && let Ok(world) = World::reading(prog, &before)
        && let Some(last) = world.log().last()
    {
        why.push(format!(
            "{}, the log as it was before another version of the program wrote in it, up to event {}, is one this version reads: the command restore puts it back",
            before.display(),
            last.seq
        ));
    }
    why
}

/// A command of the operator run.
pub fn run(name: &str, site: &Site, args: &Parsed) -> End {
    let ran = match name {
        "call" => operate::call(site, args),
        "copy" => operate::copy(site, args),
        "forget" => operate::forget(site, args),
        "operator" => operate::operator(site, args),
        "person" => person::run(site, args),
        "restore" => operate::restore(site, args),
        "status" => status::run(site, args),
        "why" => why::run(site, args),
        _ => unreachable!("{name} is no command of the operator"),
    };
    ran.unwrap_or_else(|end| end)
}
