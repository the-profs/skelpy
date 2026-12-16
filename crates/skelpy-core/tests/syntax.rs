//! The parser held to the one of the TypeScript build (docs/foundation-roadmap.md, step B2): every file of the
//! programs of the conformance suite, and the texts the grammar writes at random, read to the same items, each by its
//! kind, its name, its place, and its expression when it stands alone, or to the same mistake, at the same place, as
//! `conformance/spec/syntax.jsonl` records them. That record says what the TypeScript parser reads, and its own test
//! says it is current; the texts of the grammar are those the grammar's test gives that parser, so this parser agrees
//! with the grammar as that one does.

use serde_json::{Value as Json, json};
use skelpy_core::check::schema::expr_json;
use skelpy_core::errors::CompileError;
use skelpy_core::syntax::ast;
use skelpy_core::syntax::ast::{Item, ItemKind};
use skelpy_core::syntax::parser::{item_kind, parse};
use skelpy_core::syntax::show::show_expr;
use skelpy_core::syntax::view::{parse_icon, parse_view};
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
        ItemKind::Use { package, .. } => package.clone(),
        ItemKind::Import { module, .. } => module.clone(),
        ItemKind::Retired(_)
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
    let mut out = json!({
        "kind": item_kind(&item.kind),
        "name": name_of(&item.kind),
        "at": format!("{}:{}", item.span.line, item.span.col),
    });
    if let Some(expr) = alone {
        out["shown"] = json!(show_expr(expr));
        out["json"] = json!(written_hash(expr));
    }
    if item.exported {
        out["exported"] = json!(true);
    }
    out
}

// An expression as the first build writes it as JSON, with where its parts are, hashed as a log before 0.4 hashed
// the steps of a migration.
fn written_hash(expr: &ast::Expr) -> String {
    let text = expr_json::<std::hash::RandomState>(expr, true, None).line();
    let mut hash: u32 = 5381;
    for unit in text.encode_utf16() {
        hash = (hash << 5).wrapping_add(hash).wrapping_add(u32::from(unit));
    }
    format!("{hash:x}")
}

fn verdict(entry: &str, text: &str, file: &str) -> Json {
    let file: Arc<str> = Arc::from(file);
    let read: Result<Vec<Item>, CompileError> = match entry {
        "module" => parse(text, Some(&file)),
        "view" => parse_view(text, &file),
        _ => parse_icon(text, &file).map(|item| vec![item]),
    };
    match read {
        Ok(items) => json!({ "items": items.iter().map(sketch).collect::<Vec<_>>() }),
        Err(err) => {
            let mut mistake = json!({
                "reason": err.reason,
                "at": format!("{}:{}", err.span.line, err.span.col),
                "count": err.all.len().max(1),
            });
            if let Some(help) = &err.help {
                mistake["help"] = json!(help);
            }
            json!({ "mistake": mistake })
        }
    }
}

#[test]
fn every_program_of_the_cases_and_every_text_of_the_grammar_is_read_as_the_typescript_build_reads_it() {
    let record = std::fs::read_to_string(root().join("conformance/spec/syntax.jsonl")).expect("the record");
    let cases = root().join("conformance/cases");
    let mut wrong = Vec::new();
    let mut read = 0;
    for line in record.lines() {
        let expected: Json = serde_json::from_str(line).expect("a line of JSON");
        let file = expected["file"].as_str().expect("a file");
        let entry = expected["entry"].as_str().expect("an entry");
        let text = match expected["text"].as_str() {
            Some(text) => text.to_string(),
            None => std::fs::read_to_string(cases.join(file)).expect("a file of the cases"),
        };
        let mut got = verdict(entry, &text, file);
        got["file"] = json!(file);
        got["entry"] = json!(entry);
        if let Some(text) = expected.get("text") {
            got["text"] = text.clone();
        }
        if got != expected {
            wrong.push(format!("expected {expected}\n     got {got}"));
        }
        read += 1;
    }
    assert!(read > 3000, "{read} texts");
    assert!(
        wrong.is_empty(),
        "{} of {read} differ:\n{}",
        wrong.len(),
        wrong.iter().take(15).cloned().collect::<Vec<_>>().join("\n")
    );
}

// What the parser reads on a line, as the grammar's `~` says it: on the line where what comes before ends, ported with
// the assertions of `test/grammar.test.ts`.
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
