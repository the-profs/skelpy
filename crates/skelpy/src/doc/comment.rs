//! What a comment says, as a page shows it. It is written as comments are, and a little of Markdown is read in it, what
//! such a comment holds already: paragraphs, lists, `code`, **what matters**, links, and code on lines of its own.

/// A part of a comment.
#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    /// Lines that go on as one.
    Lines(Vec<Part>),
    /// A list, numbered or not.
    List {
        /// The number it starts at, when it is numbered: one that code stands in the middle of goes on after it.
        numbered: Option<u32>,
        /// What each line of it says.
        items: Vec<Vec<Part>>,
    },
    /// Code on lines of its own, and whether it is Skelpy's.
    Code {
        /// The lines.
        text: String,
        /// Whether it is Skelpy's: its first line says no other language.
        skelpy: bool,
    },
}

/// A part of a line.
#[derive(Debug, PartialEq, Eq)]
pub enum Part {
    /// A text.
    Text(String),
    /// A name or a piece of code, in backticks.
    Code(String),
    /// What matters, between ** signs.
    Strong(Vec<Part>),
    /// A link: what it says, and its address.
    Link(Vec<Part>, String),
}

/// The parts of a comment.
pub fn blocks(text: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut lines = text.lines().peekable();
    // The lines of a paragraph, and those of each item of a list, joined as they are read.
    let mut said = String::new();
    let mut items: Vec<String> = Vec::new();
    let mut numbered = None;
    let close = |said: &mut String, items: &mut Vec<String>, numbered: Option<u32>, out: &mut Vec<Block>| {
        if !said.is_empty() {
            out.push(Block::Lines(parts(said)));
            said.clear();
        }
        if !items.is_empty() {
            out.push(Block::List { numbered, items: items.iter().map(|item| parts(item)).collect() });
            items.clear();
        }
    };
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if let Some(language) = trimmed.strip_prefix("```") {
            close(&mut said, &mut items, numbered, &mut out);
            let indent = line.len() - line.trim_start().len();
            let code: Vec<&str> = lines.by_ref().take_while(|line| line.trim() != "```").collect();
            let code: Vec<&str> = code.iter().map(|line| line.get(indent..).unwrap_or(line.trim_start())).collect();
            let skelpy = matches!(language.trim(), "" | "sky" | "skelpy");
            out.push(Block::Code { text: code.join("\n"), skelpy });
        } else if trimmed.is_empty() {
            close(&mut said, &mut items, numbered, &mut out);
        } else if let Some((number, item)) = listed(trimmed) {
            if !said.is_empty() || !items.is_empty() && number.is_some() != numbered.is_some() {
                close(&mut said, &mut items, numbered, &mut out);
            }
            if items.is_empty() {
                numbered = number;
            }
            items.push(item.to_string());
        } else {
            // A line further in goes on with the item above it, and so does one that is not, as in Markdown.
            let on = items.last_mut().unwrap_or(&mut said);
            if !on.is_empty() {
                on.push(' ');
            }
            on.push_str(trimmed);
        }
    }
    close(&mut said, &mut items, numbered, &mut out);
    out
}

// A line of a list, its number when it has one, and what it says.
fn listed(line: &str) -> Option<(Option<u32>, &str)> {
    if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
        return Some((None, item.trim_start()));
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let item = line[digits..].strip_prefix(". ")?;
    let number = line[..digits].parse().ok().filter(|_| digits <= 3)?;
    Some((Some(number), item.trim_start()))
}

// The parts of a line. A sign that nothing closes is the sign.
fn parts(line: &str) -> Vec<Part> {
    fn close<'a>(rest: &'a str, sign: &str) -> Option<(&'a str, &'a str)> {
        let (inside, after) = rest.strip_prefix(sign)?.split_once(sign)?;
        (!inside.trim().is_empty()).then_some((inside, after))
    }
    let mut out = Vec::new();
    let mut text = String::new();
    let mut rest = line;
    while let Some(ch) = rest.chars().next() {
        let found = match ch {
            '`' => close(rest, "`").map(|(code, after)| (Part::Code(code.into()), after)),
            '*' => close(rest, "**").map(|(strong, after)| (Part::Strong(parts(strong)), after)),
            '[' => rest[1..].split_once("](").and_then(|(said, after)| {
                let (address, after) = after.split_at_checked(closing(after)?)?;
                let after = &after[1..];
                let fine = !said.contains(['[', ']']) && goes(address);
                fine.then(|| (Part::Link(parts(said), address.into()), after))
            }),
            'h' if goes(rest) && !text.ends_with(|before: char| before.is_alphanumeric()) => {
                let end = rest.find(|ch: char| ch.is_whitespace() || "<>\"".contains(ch)).unwrap_or(rest.len());
                // The sign that ends a sentence, or closes a bracket that was opened before it, is not of the address.
                let mut address = rest[..end].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'']);
                if address.ends_with(')') && !address.contains('(') {
                    address = address.trim_end_matches(')');
                }
                Some((Part::Link(vec![Part::Text(address.into())], address.into()), &rest[address.len()..]))
            }
            _ => None,
        };
        if let Some((part, after)) = found {
            if !text.is_empty() {
                out.push(Part::Text(std::mem::take(&mut text)));
            }
            out.push(part);
            rest = after;
        } else {
            text.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    if !text.is_empty() {
        out.push(Part::Text(text));
    }
    out
}

// Where the `)` is that closes an address: one that the address opens itself, `Rock_(geology)`, is of it.
fn closing(text: &str) -> Option<usize> {
    let mut open = 0;
    text.char_indices().find_map(|(at, ch)| match ch {
        '(' => {
            open += 1;
            None
        }
        ')' if open == 0 => Some(at),
        ')' => {
            open -= 1;
            None
        }
        _ => None,
    })
}

// Whether an address is one that a page may lead to: of the web, or of a mailbox.
fn goes(address: &str) -> bool {
    ["https://", "http://", "mailto:"].iter().any(|scheme| {
        address.strip_prefix(scheme).is_some_and(|rest| rest.starts_with(|ch: char| ch.is_alphanumeric()))
    })
}

/// Each piece of code that a comment says on a line, in what matters and in what a link says too.
pub fn codes(said: &str) -> Vec<String> {
    fn read(parts: Vec<Part>, out: &mut Vec<String>) {
        for part in parts {
            match part {
                Part::Code(code) => out.push(code),
                Part::Strong(parts) | Part::Link(parts, _) => read(parts, out),
                Part::Text(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    for block in blocks(said) {
        match block {
            Block::Lines(parts) => read(parts, &mut out),
            Block::List { items, .. } => items.into_iter().for_each(|item| read(item, &mut out)),
            Block::Code { .. } => {}
        }
    }
    out
}

/// The first sentence of a comment, for a list of what is there: what comes before its first full stop, or all of its
/// first lines.
pub fn first_sentence(text: &str) -> String {
    let first = text.trim_start().split("\n\n").next().unwrap_or_default();
    let joined = first.lines().map(str::trim).take_while(|line| !line.starts_with("```")).collect::<Vec<_>>().join(" ");
    let ends = |at: usize| joined[at + 1..].trim_start().chars().next().is_none_or(|next| !next.is_lowercase());
    let stop = joined
        .match_indices(['.', '?', '!'])
        .map(|(at, _)| at)
        .find(|at| joined[at + 1..].chars().next().is_none_or(char::is_whitespace) && ends(*at));
    stop.map_or(joined.as_str(), |at| &joined[..=at]).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::{Block, Part, blocks, codes, first_sentence};

    fn text(said: &str) -> Part {
        Part::Text(said.into())
    }

    #[test]
    fn a_comment_is_read_as_it_is_written() {
        let said = "How far a stone falls\nin `t`, and **no** air.\n\n- from [here](https://example.com/a_(b))\n  or there\n- 3. up\n\n2. one\n3. two\n```\nfall(2)\n  // slow\n```\nthe end";
        assert_eq!(
            blocks(said),
            [
                Block::Lines(vec![
                    text("How far a stone falls in "),
                    Part::Code("t".into()),
                    text(", and "),
                    Part::Strong(vec![text("no")]),
                    text(" air.")
                ]),
                Block::List {
                    numbered: None,
                    items: vec![
                        vec![
                            text("from "),
                            Part::Link(vec![text("here")], "https://example.com/a_(b)".into()),
                            text(" or there")
                        ],
                        vec![text("3. up")]
                    ]
                },
                Block::List { numbered: Some(2), items: vec![vec![text("one")], vec![text("two")]] },
                Block::Code { text: "fall(2)\n  // slow".into(), skelpy: true },
                Block::Lines(vec![text("the end")]),
            ]
        );
    }

    #[test]
    fn a_sign_that_nothing_closes_is_itself_and_no_address_runs_code() {
        for said in ["2 * 3 ** 4", "a ` b", "[x](javascript:alert)", "[a] (b)", "``", "sethttps://a.b", "http:// is"] {
            assert_eq!(blocks(said), [Block::Lines(vec![text(said)])], "{said}");
        }
        let link = |address: &str| Part::Link(vec![text(address)], address.into());
        assert_eq!(
            blocks("see https://example.com/a_(b), (http://example.com)."),
            [Block::Lines(vec![
                text("see "),
                link("https://example.com/a_(b)"),
                text(", ("),
                link("http://example.com"),
                text(").")
            ])]
        );
    }

    #[test]
    fn code_is_read_wherever_a_line_says_it() {
        let code = |code: &str| Part::Code(code.into());
        assert_eq!(
            blocks("**`cut` first**, and [how `fall` works](https://a.b)"),
            [Block::Lines(vec![
                Part::Strong(vec![code("cut"), text(" first")]),
                text(", and "),
                Part::Link(vec![text("how "), code("fall"), text(" works")], "https://a.b".into()),
            ])]
        );
        assert_eq!(codes("**`cut`**\n- `a.b` [`c`](https://a.b)\n```\n`d`\n```"), ["cut", "a.b", "c"]);
    }

    #[test]
    fn the_first_sentence_ends_at_its_stop() {
        for (all, first) in [
            ("A stone. It falls.", "A stone."),
            ("A stone of 1.5 kg, e.g. this\none, falls. Fast.", "A stone of 1.5 kg, e.g. this one, falls."),
            ("No stop\n\nMore.", "No stop"),
            ("Is it? Yes.", "Is it?"),
            ("", ""),
        ] {
            assert_eq!(first_sentence(all), first);
        }
    }
}
