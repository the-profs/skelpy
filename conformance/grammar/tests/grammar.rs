//! The grammar of docs/spec/grammar.md against the parser: every file of the programs of the conformance suite that
//! the parser reads, the grammar takes, and every one it refuses, the grammar refuses or a rule the grammar does not
//! hold refuses; every text the grammar writes at random, the parser reads, or refuses by such a rule. The published
//! grammars are what the specification makes, and say what it says.

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};

use regex::Regex;
use skelpy_core::syntax::ast::{Item, ItemKind};
use skelpy_core::syntax::lexer::{KEYWORDS, PREC};
use skelpy_core::syntax::parser::{NOT_CURRENCIES, parse};
use skelpy_core::syntax::view::{EVENTS, FORBIDDEN, NAMED, VOID, parse_icon, parse_view};
use skelpy_core::value::time::UNITS;
use skelpy_grammar::core::{Node, effective};
use skelpy_grammar::earley::{Read, Recognizer};
use skelpy_grammar::files::program_files;
use skelpy_grammar::publish::{GBNF, LARK, lark_terminals, plain, reached, terminal_name, visit_refs};
use skelpy_grammar::read::{Op, Written, read_grammar};
use skelpy_grammar::reread::{reread_gbnf, reread_lark};
use skelpy_grammar::sample::Sampler;
use skelpy_grammar::{Core, grammar_core, published, root, spec};

static CORE: LazyLock<Core> = LazyLock::new(grammar_core);
static RECOGNIZER: LazyLock<Recognizer> = LazyLock::new(|| Recognizer::new(&CORE));

// Each rule the grammar does not hold, as the specification names it, and the mistakes it is refused with.
static RULES: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    [
        ("end-tag", r"^</\S+> closes <\S+>$"),
        ("once", r" says (.+ )?once\b|^\S+ is already set$| is written twice (in|on) <| is given twice$"),
        ("int", r" is larger than (an Int|an amount|any whole number) holds, "),
        ("order", r"^U\+[0-9A-F]+ here changes the order "),
        (
            "name",
            r"^\S+ is named twice$|^\S+ is a part of .+ here(, and only a var is changed)?$|^\S+ is named in a part of a shape ",
        ),
        (
            "shape",
            r"^\S+ is written twice in a shape$|^a shape takes a text as it is, and this one has a hole$| takes whatever is there, and asks nothing$|^is asks for a shape, and .+ is a (value|pattern)$",
        ),
        (
            "let-else",
            r"^the lines after this let read what it names, |, and this else is never reached$|^a let with an else is for the lines after it, |, and an else of a let leaves them$",
        ),
        ("return", r"^a (test|bench) has no return, "),
        ("limit", r"^a for of a (test|bench) goes over the whole list|^a for in an effect says how many "),
        ("after-question", r"^a value follows a \? on its line$"),
        ("two-minuses", r"^-- goes on with nothing on its line$"),
        ("depth", r" is nested deeper than \d+ levels$"),
        (
            "address",
            r" is not an address of (a model|a service): |^an address holds no password|^the address of a service is where its paths start|^a model is named, as its address knows it$|^a key is read from the environment$",
        ),
        ("header", r" is not a header of HTTP a key is sent in$"),
        ("character", r" is not a character$"),
        ("on-its-line", r#"^a \{ in a text is not closed$|^a text between """ is not closed on its line$"#),
        ("margin", r#"^a line starts before the """ that closes its text$"#),
        ("pattern", r#"^expected a string$|, found r".*"$"#),
        ("link", r" is an address of the web, mailto:, or a path, and not |^an animation does not set an address$"),
        ("setup-end", r"<skelpy setup>|</skelpy>"),
    ]
    .into_iter()
    .map(|(rule, pattern)| (rule, Regex::new(pattern).expect("a pattern")))
    .collect()
});

// The parser's reading of a text: its mistake without its place, and whether it holds a screen of nodes in a module.
fn parsed(entry: &str, text: &str, file: &str) -> (Option<String>, bool) {
    let file: Arc<str> = Arc::from(file);
    let read: Result<Vec<Item>, _> = match entry {
        "module" => parse(text, Some(&file)),
        "view" => parse_view(text, &file),
        _ => parse_icon(text, &file).map(|item| vec![item]),
    };
    match read {
        Ok(items) => {
            (None, items.iter().any(|item| matches!(item.kind, ItemKind::OldScreen(_) | ItemKind::OldComponent { .. })))
        }
        Err(err) => (Some(err.reason.lines().next().unwrap_or("").to_string()), false),
    }
}

fn rule_of(mistake: &str) -> Option<&'static str> {
    RULES.iter().find(|(_, pattern)| pattern.is_match(mistake)).map(|(rule, _)| *rule)
}

#[test]
fn is_written_in_the_specification_and_the_published_grammars_are_what_it_makes() {
    for (path, text) in published(&CORE).expect("the published grammars") {
        let current = std::fs::read_to_string(&path).unwrap_or_default();
        assert!(
            current == text,
            "{} is not what docs/spec/grammar.md makes: run cargo run -p skelpy-grammar",
            path.display()
        );
    }
}

// A part as it reads, the same however it is grouped: sequences and choices in one another made one, and every set
// as the characters it takes.
#[derive(Debug, PartialEq)]
enum Shape {
    Ref(String),
    Set(Vec<(u32, u32)>),
    Lit(String),
    Rep(Op, Box<Shape>),
    Seq(Vec<Shape>),
    Alt(Vec<Shape>),
    Empty,
}

fn shape(node: &Node, name: &dyn Fn(&str) -> String) -> Shape {
    match node {
        Node::Ref(rule) => Shape::Ref(name(rule)),
        Node::Class { ranges, negated } => Shape::Set(effective(ranges, *negated)),
        Node::Lit(s) => Shape::Lit(s.clone()),
        Node::Rep { op, item } => Shape::Rep(*op, Box::new(shape(item, name))),
        Node::Seq(items) => Shape::Seq(
            items
                .iter()
                .flat_map(|item| match shape(item, name) {
                    Shape::Seq(inner) if matches!(item, Node::Seq(_)) => inner,
                    other => vec![other],
                })
                .collect(),
        ),
        Node::Alt(items) => Shape::Alt(
            items
                .iter()
                .flat_map(|item| match shape(item, name) {
                    Shape::Alt(inner) if matches!(item, Node::Alt(_)) => inner,
                    other => vec![other],
                })
                .collect(),
        ),
        Node::Empty => Shape::Empty,
    }
}

#[test]
fn each_published_grammar_holds_the_rules_of_the_specification_as_they_are() {
    let files = published(&CORE).expect("the published grammars");
    let same = |text: &str, entry: &str| {
        let reread = reread_gbnf(text).expect("GBNF read back");
        for rule in reached(&CORE, &[entry]) {
            let body = plain(&CORE.rules[&rule]).expect("a rule that is not empty");
            let written = (GBNF.name)(&rule);
            assert_eq!(shape(&reread[&written], &|n| n.to_string()), shape(&body, GBNF.name), "{rule}");
        }
    };
    same(&files[0].1, "module");
    same(&files[1].1, "view");
    same(&files[2].1, "icon");
    // In Lark, a rule of characters that names no rule of the language is one terminal, and the rules are the others.
    let terminals = lark_terminals(&CORE);
    let lark = reread_lark(&files[3].1).expect("Lark read back");
    let rules = lark.rules;
    let name = |rule: &str| if terminals.contains_key(rule) { terminal_name(rule) } else { (LARK.name)(rule) };
    for (written, body) in &rules {
        let rule = CORE.rules.keys().find(|key| (LARK.name)(key) == *written).expect("a rule of the grammar");
        let plain = plain(&CORE.rules[rule]).expect("a rule that is not empty");
        assert_eq!(shape(body, &|n| n.to_string()), shape(&plain, &name), "{rule}");
    }
    // The terminals written are the ones the rules name, each with the pattern made from its rule.
    let patterns: BTreeMap<String, String> =
        terminals.iter().map(|(rule, pattern)| (terminal_name(rule), pattern.clone())).collect();
    let mut named = std::collections::BTreeSet::new();
    for body in rules.values() {
        visit_refs(body, &mut |reference| {
            if patterns.contains_key(reference) {
                named.insert(reference.to_string());
            }
        });
    }
    assert!(named.len() > 20, "{} terminals", named.len());
    let expected: BTreeMap<String, String> =
        named.iter().map(|reference| (reference.clone(), patterns[reference].clone())).collect();
    let written: BTreeMap<String, String> = lark.terminals.into_iter().collect();
    assert_eq!(written, expected);
}

#[test]
fn each_terminal_of_lark_takes_what_its_rule_takes_and_nothing_else() {
    let mut sampler = Sampler::new(&CORE, 20_261_215);
    let mut checked = 0;
    for (rule, pattern) in lark_terminals(&CORE) {
        // Python and Rust read these patterns alike, `\U` and its eight digits too.
        let regex = Regex::new(&format!("^(?:{pattern})$")).unwrap_or_else(|err| panic!("{rule}: {err}"));
        for _ in 0..25 {
            let text = sampler.sample(&rule);
            assert!(regex.is_match(&text), "{rule} does not take {text:?}");
            for more in ["a", "_", "-", " ", "/", "\n", "\"", "{", "<", "0"] {
                let longer = format!("{text}{more}");
                assert_eq!(regex.is_match(&longer), RECOGNIZER.read(&rule, &longer).ok(), "{rule}: {longer:?}");
            }
            checked += 1;
        }
    }
    assert!(checked > 500, "{checked} texts");
}

#[test]
fn takes_every_file_of_the_programs_of_the_cases_that_the_parser_reads_and_only_those_but_by_its_rules() {
    let mut wrong = Vec::new();
    let files = program_files(&root().join("conformance/cases"));
    assert!(files.len() > 2000, "{} files", files.len());
    for file in files {
        let text = std::fs::read_to_string(&file.path).expect("a file of the cases");
        let (mistake, old) = parsed(file.entry, &text, &file.name);
        // A screen of nodes in a module is read only so that `check --fix` can move it to a view: it is not Skelpy.
        if old {
            continue;
        }
        let read = RECOGNIZER.read(file.entry, &text);
        match (&mistake, read) {
            (None, Read::Stops(at)) => {
                let line = text.chars().take(at).filter(|&c| c == '\n').count() + 1;
                wrong.push(format!("{}:{line}: the parser reads it, and the grammar stops", file.name));
            }
            (Some(mistake), Read::Takes) if rule_of(mistake).is_none() => {
                wrong.push(format!("{}: the grammar takes it, and the parser says {mistake}", file.name));
            }
            _ => {}
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn writes_only_what_the_parser_reads_or_refuses_by_a_rule_the_grammar_does_not_hold() {
    let mut wrong = Vec::new();
    for (entry, file) in [("module", "s.sky"), ("view", "Sample.skyview"), ("icon", "icons/Sample.svg")] {
        let mut sampler = Sampler::new(&CORE, 20_261_215);
        for _ in 0..300 {
            let text = sampler.sample(entry);
            if let (Some(mistake), _) = parsed(entry, &text, file)
                && rule_of(&mistake).is_none()
            {
                wrong.push(format!("{entry}: {mistake}\n{text}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[test]
fn lists_the_rules_it_does_not_hold_each_with_the_mistakes_it_is_refused_with() {
    let markdown = std::fs::read_to_string(spec()).expect("the specification");
    let table = &markdown[markdown.find("## What the grammar does not hold").expect("the table")..];
    let row = Regex::new(r"(?m)^\| `([a-z-]+)` \|").expect("a pattern");
    let mut named: Vec<&str> = row.captures_iter(table).map(|m| m.get(1).expect("a rule").as_str()).collect();
    named.sort_unstable();
    let mut held: Vec<&str> = RULES.iter().map(|(rule, _)| *rule).collect();
    held.sort_unstable();
    assert_eq!(named, held);
}

fn literals(w: &Written) -> Vec<String> {
    match w {
        Written::Lit { s, .. } => vec![s.clone()],
        Written::Alt(items) | Written::Seq(items) => items.iter().flat_map(literals).collect(),
        Written::Rep { item, .. } | Written::Gap { item, .. } => literals(item),
        Written::Diff { base, .. } => literals(base),
        _ => Vec::new(),
    }
}

fn sorted<S: AsRef<str>>(items: impl IntoIterator<Item = S>) -> Vec<String> {
    let mut out: Vec<String> = items.into_iter().map(|s| s.as_ref().to_string()).collect();
    out.sort();
    out
}

#[test]
fn says_the_words_of_the_language_and_the_other_lists_as_the_lexer_and_the_parser_hold_them() {
    let markdown = std::fs::read_to_string(spec()).expect("the specification");
    let written = read_grammar(&markdown).expect("the grammar");
    let texts = |name: &str| sorted(literals(&written[name].body));
    assert_eq!(texts("keyword"), sorted(KEYWORDS));
    assert_eq!(texts("unit"), sorted(UNITS.map(|(unit, _)| unit)));
    assert_eq!(texts("event_name"), sorted(EVENTS));
    let Written::Diff { minus, .. } = &written["currency"].body else { panic!("currency is a word without texts") };
    let three = KEYWORDS.iter().filter(|k| k.len() == 3 && k.bytes().all(|b| b.is_ascii_lowercase()));
    assert_eq!(sorted(literals(minus)), sorted(NOT_CURRENCIES.iter().chain(three)));
    let entities = literals(&written["entity"].body)
        .into_iter()
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_lowercase()));
    assert_eq!(sorted(entities), sorted(NAMED.iter().map(|(name, _)| *name)));
    // A void element is written without its end, and one that runs code or loads a page is not written at all.
    let Written::Diff { minus: tags, .. } = &written["html_tag"].body else {
        panic!("html_tag is a word without texts")
    };
    let mut voids = texts("void_tag");
    voids.push("input".to_string());
    assert_eq!(sorted(voids), sorted(VOID.iter().filter(|tag| !FORBIDDEN.contains(tag))));
    let left_out = literals(tags);
    for tag in FORBIDDEN.iter().chain(VOID) {
        assert!(left_out.iter().any(|t| t == tag), "{tag} is not left out of html_tag");
    }
    let table = &markdown[markdown.find("How tightly each operator binds").expect("the table")
        ..markdown.find("## A view").expect("a view")];
    let row = Regex::new(r"(?m)^\| ((?:`[^`]+` ?)+) \| (\d) \|$").expect("a pattern");
    let op = Regex::new(r"`([^`]+)`").expect("a pattern");
    let mut binds = BTreeMap::new();
    for m in row.captures_iter(table) {
        let level: u8 = m[2].parse().expect("a level");
        for o in op.captures_iter(&m[1]) {
            // A `|` in a table of Markdown is written `\|`.
            binds.insert(o[1].replace("\\|", "|"), level);
        }
    }
    let mut held: BTreeMap<String, u8> = PREC.iter().map(|(op, level)| ((*op).to_string(), *level)).collect();
    held.insert("is".to_string(), 3);
    held.insert("in".to_string(), 3);
    assert_eq!(binds, held);
}
