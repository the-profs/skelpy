//! The mistakes of a program as data: for `skelpy check --json` and for an agent through `skelpy mcp`. Each has its
//! file, line, column, reason, and, when the compiler can tell, what to try, the same as a person reads them; the name
//! of its kind, whose page `skelpy explain` prints; and the edits that mend it, when the compiler is sure of them.

use super::CompileError;
use super::fix::{Fix, fix_of};
use super::kinds::kind_of;
use crate::value::json::Json;

/// Each mistake as JSON. `entry` names the program's file, for a mistake that names none; `lines_of` gives the lines of
/// a file of the program by the name its places carry, the entry's for none, which the edits are checked against.
#[must_use]
pub fn diagnostics(err: &CompileError, entry: &str, lines_of: &dyn Fn(Option<&str>) -> Option<Vec<String>>) -> Json {
    let all = if err.all.is_empty() { std::slice::from_ref(err) } else { err.all.as_slice() };
    Json::List(
        all.iter()
            .map(|item| {
                let mut fields = vec![
                    ("file".to_string(), Json::Text(item.span.file.as_deref().unwrap_or(entry).to_string())),
                    ("line".to_string(), Json::Int(i64::from(item.span.line))),
                    ("col".to_string(), Json::Int(i64::from(item.span.col))),
                    ("reason".to_string(), Json::Text(item.reason.clone())),
                ];
                if let Some(help) = item.help.as_ref().filter(|help| !help.is_empty()) {
                    fields.push(("help".into(), Json::Text(help.clone())));
                }
                if let Some(kind) = kind_of(&item.reason) {
                    fields.push(("kind".into(), Json::Text(kind.into())));
                }
                if let Some(fix) = fix_of(item, lines_of, entry) {
                    fields.push(("fix".into(), fix_json(&fix)));
                }
                Json::Object(fields)
            })
            .collect(),
    )
}

fn fix_json(fix: &Fix) -> Json {
    let edits = fix
        .edits
        .iter()
        .map(|edit| {
            let mut fields = vec![
                ("line".to_string(), Json::Int(i64::from(edit.line))),
                ("col".to_string(), Json::Int(i64::from(edit.col))),
                ("endLine".to_string(), Json::Int(i64::from(edit.end_line))),
                ("endCol".to_string(), Json::Int(i64::from(edit.end_col))),
                ("text".to_string(), Json::Text(edit.text.clone())),
            ];
            if let Some(file) = &edit.file {
                fields.push(("file".into(), Json::Text(file.clone())));
            }
            Json::Object(fields)
        })
        .collect();
    Json::Object(vec![("title".into(), Json::Text(fix.title.clone())), ("edits".into(), Json::List(edits))])
}
