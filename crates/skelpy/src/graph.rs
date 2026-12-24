//! `skelpy graph`: the files of a program, and what each one imports and uses.

use crate::End;
use crate::args::Parsed;
use crate::check::{entry_of, lines_of};
use skelpy_core::errors::render::{COMMAND, render_errors};
use skelpy_core::package::Failure;
use skelpy_core::package::read::read_units;
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::text::own_name;
use skelpy_runtime::disk::DiskTree;
use std::path::Path;

/// Runs `skelpy graph`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_of(&args.pos[0]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let at = Path::new(&file);
    let Some(bytes) = std::fs::read(at).ok() else { return End::Failed(format!("no file {file}")) };
    let source = read_source(&String::from_utf8_lossy(&bytes));
    let dir = at.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let entry = at.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let (units, reading) = read_units(&source, &DiskTree::new(dir), &entry, false);
    let mut units = match units {
        Ok(units) => units,
        Err(Failure::Said(why)) => return End::Failed(why),
        Err(Failure::Mistake(err)) => {
            eprintln!("{}", render_errors(&err, &file, &lines_of(&source, &reading), &COMMAND));
            return End::Code(1);
        }
    };
    // The entry first, then each module in the order it is read, each after what it imports. A view names the program's
    // file by its name, which is the module "" once read.
    units.sort_by_key(|unit| !unit.path.is_empty());
    let entry_name = entry.strip_suffix(".sky").unwrap_or(&entry).to_string();
    for unit in &units {
        let name = match &unit.file {
            Some(file) => file.clone(),
            None if unit.path.is_empty() => entry.clone(),
            None => format!("{}.sky", unit.path.replace('.', "/")),
        };
        println!("{name}");
        for item in &unit.items {
            match &item.kind {
                ItemKind::Use { package, .. } => println!("  use {package} (package)"),
                ItemKind::Import { module, as_, names, .. } => {
                    let module = if module.is_empty() { entry_name.as_str() } else { module.as_str() };
                    let last = own_name(module);
                    let as_ =
                        as_.as_deref().filter(|as_| *as_ != last).map(|as_| format!(" as {as_}")).unwrap_or_default();
                    let names = names.as_ref().map(|names| {
                        let shown: Vec<String> = names
                            .iter()
                            .map(|n| if n.as_ == n.name { n.name.clone() } else { format!("{} as {}", n.name, n.as_) })
                            .collect();
                        format!(" {{ {} }}", shown.join(", "))
                    });
                    let word = if item.exported { "export import" } else { "import" };
                    println!("  {word} {module}{as_}{}", names.unwrap_or_default());
                }
                _ => {}
            }
        }
    }
    End::Code(0)
}
