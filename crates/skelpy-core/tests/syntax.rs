//! The parser held to the record of what a parser reads (conformance/spec/syntax.jsonl), which the parser of the
//! TypeScript build wrote and this one writes now (docs/foundation-roadmap.md, steps B2 and B12): every file of the
//! programs of the conformance suite, and the texts the grammar wrote at random, read to their items, each by its kind,
//! its name, its place, and its expression when it stands alone, or to their mistake, at its place.

use skelpy_core::check::schema::{Fields, expr_json};
use skelpy_core::errors::CompileError;
use skelpy_core::log::rename::Renames;
use skelpy_core::syntax::ast;
use skelpy_core::syntax::ast::{Item, ItemKind};
use skelpy_core::syntax::parser::{item_kind, parse};
use skelpy_core::syntax::show::{show_expr, show_type};
use skelpy_core::syntax::view::{parse_icon, parse_view};
use skelpy_core::value::json::Json;
use std::path::Path;
use std::sync::Arc;

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn name_of(item: &ItemKind) -> String {
    match item {
        ItemKind::Shared(ast::Shared { name, .. })
        | ItemKind::Record(ast::Record { name, .. })
        | ItemKind::Purpose(ast::Purpose { name, .. })
        | ItemKind::View(ast::View { name, .. })
        | ItemKind::Message(ast::Message { name, .. })
        | ItemKind::Pure(ast::Pure { name, .. })
        | ItemKind::Versioned(ast::Pure { name, .. })
        | ItemKind::Interface(ast::Interface { name, .. })
        | ItemKind::Effect(ast::Effect { name, .. })
        | ItemKind::Relation { name, .. }
        | ItemKind::Flow(ast::Flow { name, .. })
        | ItemKind::Enum(ast::Enum { name, .. })
        | ItemKind::Test(ast::Test { name, .. })
        | ItemKind::Component(ast::Component { name, .. })
        | ItemKind::OldComponent { name, .. }
        | ItemKind::Asset { name, .. }
        | ItemKind::Widget(ast::Widget { name, .. })
        | ItemKind::Every(ast::Every { name, .. })
        | ItemKind::Gate(ast::Gate { name, .. }) => name.clone(),
        ItemKind::Screen(screen) => screen.name.clone(),
        ItemKind::OldScreen(screen) => screen.name.clone(),
        ItemKind::Secret(secret) => secret.name.clone(),
        ItemKind::Migrate(ast::Migrate { record, .. }) | ItemKind::Tenant { record, .. } => record.clone(),
        ItemKind::Implement(ast::Implement { interface, of, .. }) => {
            format!("{} for {}", interface.name, show_type(of))
        }
        ItemKind::Use { package, .. } => package.clone(),
        ItemKind::Import { module, .. } => module.clone(),
        ItemKind::Retired(_)
        | ItemKind::LogKeep(_)
        | ItemKind::Sheet { .. }
        | ItemKind::Texts { .. }
        | ItemKind::Invariant(ast::Invariant { .. }) => String::new(),
    }
}

fn sketch(item: &Item) -> Json {
    let alone = match &item.kind {
        ItemKind::Shared(ast::Shared { init, .. }) => Some(init),
        ItemKind::Pure(ast::Pure { body, .. }) | ItemKind::Migrate(ast::Migrate { body, .. }) => Some(body),
        ItemKind::Invariant(ast::Invariant { expr, .. }) => Some(expr),
        _ => None,
    };
    let mut out = vec![
        ("kind".to_string(), Json::Text(item_kind(&item.kind).to_string())),
        ("name".to_string(), Json::Text(name_of(&item.kind))),
        ("at".to_string(), Json::Text(format!("{}:{}", item.span.line, item.span.col))),
    ];
    if let Some(expr) = alone {
        out.push(("shown".to_string(), Json::Text(show_expr(expr))));
        out.push(("json".to_string(), Json::Text(written_hash(expr))));
    }
    if item.exported {
        out.push(("exported".to_string(), Json::Bool(true)));
    }
    Json::Object(out)
}

// An expression as the first build writes it as JSON, with where its parts are, hashed as a log before 0.4 hashed
// the steps of a migration.
fn written_hash(expr: &ast::Expr) -> String {
    let text = expr_json(expr, Fields::Placed, &Renames::default()).line();
    let mut hash: u32 = 5381;
    for unit in text.encode_utf16() {
        hash = (hash << 5).wrapping_add(hash).wrapping_add(u32::from(unit));
    }
    format!("{hash:x}")
}

// What a text reads to: its items, or its mistake.
fn verdict(entry: &str, text: &str, file: &str) -> (String, Json) {
    let file: Arc<str> = Arc::from(file);
    let read: Result<Vec<Item>, CompileError> = match entry {
        "module" => parse(text, Some(&file)),
        "view" => parse_view(text, &file),
        _ => parse_icon(text, &file).map(|item| vec![item]),
    };
    match read {
        Ok(items) => ("items".to_string(), Json::List(items.iter().map(sketch).collect())),
        Err(err) => {
            let mut mistake = vec![
                ("reason".to_string(), Json::Text(err.reason.clone())),
                ("at".to_string(), Json::Text(format!("{}:{}", err.span.line, err.span.col))),
            ];
            if let Some(help) = &err.help {
                mistake.push(("help".to_string(), Json::Text(help.clone())));
            }
            mistake.push(("count".to_string(), Json::Int(i64::try_from(err.all.len().max(1)).expect("a count"))));
            ("mistake".to_string(), Json::Object(mistake))
        }
    }
}

// Each file of the programs of the cases the grammar is of, by its path from the cases with `/`, and its rule: a
// module, a view, or an icon of an `icons` folder; in the order of their UTF-16.
fn program_files(dir: &Path, cases: &Path, out: &mut Vec<(String, &'static str)>) {
    for entry in std::fs::read_dir(dir).expect("a folder").flatten() {
        let path = entry.path();
        if path.is_dir() {
            program_files(&path, cases, out);
            continue;
        }
        let name = path.strip_prefix(cases).expect("in the cases").to_string_lossy().replace('\\', "/");
        // Written in lower case, as the compiler reads them.
        let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
        let rule = if extension == "sky" {
            "module"
        } else if extension == "skyview" {
            "view"
        } else if extension == "svg" && (name.starts_with("icons/") || name.contains("/icons/")) {
            "icon"
        } else {
            continue;
        };
        out.push((name, rule));
    }
}

fn line(file: &str, entry: &str, text: Option<&str>, read: (String, Json)) -> String {
    let mut fields =
        vec![("file".to_string(), Json::Text(file.to_string())), ("entry".to_string(), Json::Text(entry.to_string()))];
    if let Some(text) = text {
        fields.push(("text".to_string(), Json::Text(text.to_string())));
    }
    fields.push(read);
    Json::Object(fields).line()
}

/// The record: every file of the programs of the cases, read; then the texts the grammar writes at random
/// (`conformance/grammar/src/sample.rs`).
fn syntax_record() -> String {
    let cases = root().join("conformance/cases");
    let mut files = Vec::new();
    program_files(&cases, &cases, &mut files);
    files.sort_by(|a, b| skelpy_core::text::order(&a.0, &b.0));
    let mut out = String::new();
    for (file, entry) in &files {
        let text = std::fs::read_to_string(cases.join(file)).expect("a file of the cases");
        out.push_str(&line(file, entry, None, verdict(entry, &text, file)));
        out.push('\n');
    }
    // The texts the grammar writes at random, as the tests of the grammar give them to the parser.
    let core = skelpy_grammar::grammar_core();
    for (entry, file) in [("module", "s.sky"), ("view", "Sample.skyview"), ("icon", "icons/Sample.svg")] {
        let mut sampler = skelpy_grammar::sample::Sampler::new(&core, 20_261_215);
        for _ in 0..300 {
            let text = sampler.sample(entry);
            out.push_str(&line(file, entry, Some(&text), verdict(entry, &text, file)));
            out.push('\n');
        }
    }
    out
}

#[test]
fn every_program_of_the_cases_and_every_text_of_the_grammar_is_read_as_the_record_says() {
    let made = syntax_record();
    assert!(made.lines().count() > 3000, "{} texts", made.lines().count());
    let path = root().join("conformance/spec/syntax.jsonl");
    if std::env::var_os("SKELPY_WRITE").is_some() {
        std::fs::write(&path, &made).expect("the record is written");
        return;
    }
    let held = std::fs::read_to_string(&path).expect("the record");
    let first = held.lines().zip(made.lines()).position(|(a, b)| a != b);
    assert!(
        held == made,
        "conformance/spec/syntax.jsonl is not what this build reads, from line {}; `SKELPY_WRITE=1 cargo test` writes it:\n  held {}\n  made {}",
        first.map_or(held.lines().count().min(made.lines().count()), |at| at) + 1,
        first.and_then(|at| held.lines().nth(at)).unwrap_or(""),
        first.and_then(|at| made.lines().nth(at)).unwrap_or(""),
    );
}

// What the parser reads on a line, as the grammar's `~` says it: on the line where what comes before ends, ported with
// the assertions of the first build's tests of the grammar.
mod on_a_line {
    use skelpy_core::syntax::ast;
    use skelpy_core::syntax::ast::{Aggregate, ExprKind, Item, ItemKind, Stmt, StmtKind};
    use skelpy_core::syntax::parser::parse;

    fn first(source: &str) -> Item {
        parse(source, None).expect("it parses").remove(0)
    }

    fn body(source: &str) -> Vec<Stmt> {
        match first(&format!("effect e() {{\n{source}\n}}")).kind {
            ItemKind::Effect(ast::Effect { body, .. }) => body,
            other => panic!("{other:?}"),
        }
    }

    fn init(source: &str) -> ExprKind {
        match first(source).kind {
            ItemKind::Shared(ast::Shared { init, .. }) => init.kind,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_currency_is_on_the_line_where_its_value_ends() {
        assert!(matches!(init("shared p = f(\n1\n) eur"), ExprKind::Currency { .. }));
        assert!(matches!(init("shared p = \"a\nb\" eur"), ExprKind::Currency { .. }));
        assert!(parse("shared p = f(1)\neur", None).is_err());
    }

    #[test]
    fn key_after_the_organisation_of_an_after_is_the_after_s() {
        let StmtKind::After(after) = &body("after 0.ms remind() in org key k")[0].kind else { panic!() };
        assert_eq!(after.name, "remind");
        assert!(matches!(&after.key.as_ref().unwrap().kind, ExprKind::Name(k) if k == "k"));
        assert!(matches!(&after.in_.as_ref().unwrap().kind, ExprKind::Name(org) if org == "org"));
    }

    #[test]
    fn a_gesture_takes_a_text_and_arguments_on_its_line_only() {
        let kinds: Vec<bool> =
            body("tell focus\n\"x\"").iter().map(|stmt| matches!(stmt.kind, StmtKind::Tell { .. })).collect();
        assert_eq!(kinds, [true, false]);
        let StmtKind::Tell { op, arg, args, .. } = &body("tell download \"a.csv\"(t)")[0].kind else { panic!() };
        assert_eq!((op.as_str(), arg.as_str(), args.len()), ("download", "a.csv", 1));
    }

    #[test]
    fn first_and_last_with_their_block_are_a_line_of_their_own() {
        let StmtKind::Result(expr) = &body("first(xs) { r in r.ok } by turn")[0].kind else { panic!() };
        assert!(matches!(&expr.kind, ExprKind::Map { agg: Some(Aggregate::First), by: Some(by), .. } if by == "turn"));
    }

    #[test]
    fn a_comma_after_a_field_s_purposes_that_the_next_field_follows_is_the_record_s() {
        let ItemKind::Record(ast::Record { fields, .. }) = first("record R { a: Text for support, b: Int }").kind
        else {
            panic!()
        };
        let read: Vec<(String, Option<Vec<String>>)> =
            fields.into_iter().map(|field| (field.name, field.purposes)).collect();
        assert_eq!(read, [("a".to_string(), Some(vec!["support".to_string()])), ("b".to_string(), None)]);
        let ItemKind::Record(ast::Record { fields, .. }) =
            first("record R { personal a of b:\n  Text keep 2.years }").kind
        else {
            panic!()
        };
        assert_eq!(fields[0].keep, Some(2.0 * 365.0 * 86_400_000.0));
    }
}
