//! Code on a page: what each name in it stands for, by the names that its file has.

use skelpy_core::check::modules::canonical;
use skelpy_core::syntax::lexer::{Piece, StrPart, Tok, TokKind, pieces};
use skelpy_core::text::starts_upper;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::sync::Arc;

/// What the names of a file stand for, each by its name in the whole program.
#[derive(Default)]
pub struct Names {
    /// What it declares and what it imports by its name; of a tag, its enum.
    pub each: HashMap<String, String>,
    /// The module that each name of one stands for.
    pub modules: HashMap<String, String>,
    /// The module of the file itself, and the package it is of.
    pub module: String,
    pub pkg: Option<String>,
    /// What each name of a module stands for that is not its own: what the module gives again, and a tag, its enum.
    pub again: Arc<HashMap<String, String>>,
}

/// A name that a file writes: what it stands for, and how many words it takes, `orders.place` three.
struct Named {
    whole: String,
    words: usize,
}

fn id(tok: Option<&Tok>) -> Option<&str> {
    match &tok?.kind {
        TokKind::Id(name) => Some(name),
        _ => None,
    }
}

fn is_sign(tok: Option<&Tok>, sign: &str) -> bool {
    tok.is_some_and(|tok| matches!(&tok.kind, TokKind::Sym(one) if one == sign))
}

impl Names {
    /// What a name written with its parts stands for, `orders.place`, and how many of them say it.
    pub fn path(&self, parts: &[&str]) -> Option<(String, usize)> {
        let first = parts.first()?;
        if let Some(whole) = self.each.get(*first) {
            return Some((whole.clone(), 1));
        }
        Some((self.own(canonical(self.modules.get(*first)?, parts.get(1)?)), 2))
    }

    /// The name that a declaration has where it is written, of one that a module gives.
    pub fn own(&self, whole: String) -> String {
        self.again.get(&whole).cloned().unwrap_or(whole)
    }

    /// Whether the file may name a declaration, by its name in the whole program: one of its own, one that it imports,
    /// or one of a module that it does.
    pub fn knows(&self, whole: &str) -> bool {
        let module = whole.rsplit_once('.').map_or("", |(module, _)| module);
        let gives =
            |given: &str| given.rsplit_once('.').is_some_and(|(of, _)| self.modules.values().any(|one| one == of));
        self.module == module
            || self.each.values().any(|one| one == whole)
            || self.modules.values().any(|one| one == module)
            || self.again.iter().any(|(given, own)| own == whole && gives(given))
    }

    // The name that a word starts, when it is one of a declaration. A field is no name of the file, though it may be
    // written as one: `stone.weight`, and the `weight:` of a record that is made.
    fn at(&self, toks: &[&Tok], at: usize, only_kinds: bool) -> Option<Named> {
        let next = |n: usize| toks.get(at + n).copied();
        let name = id(next(0))?;
        let field = at > 0 && is_sign(Some(toks[at - 1]), ".");
        let second = id(next(2)).filter(|_| is_sign(next(1), "."));
        let of_kind = starts_upper(second.unwrap_or(name));
        let labels = !of_kind && (only_kinds || is_sign(next(1), ":"));
        if field || labels {
            return None;
        }
        let (whole, parts) = self.path(&[Some(name), second].into_iter().flatten().collect::<Vec<_>>())?;
        Some(Named { whole, words: 2 * parts - 1 })
    }

    /// Every declaration that a text names, those in the holes of its texts too.
    pub fn in_code(&self, code: &Code) -> BTreeSet<String> {
        fn read(names: &Names, toks: &[&Tok], only_kinds: bool, out: &mut BTreeSet<String>) {
            for (at, tok) in toks.iter().enumerate() {
                out.extend(names.at(toks, at, only_kinds).map(|named| named.whole));
                let TokKind::Str { parts, .. } = &tok.kind else { continue };
                for part in parts {
                    if let StrPart::Hole { toks, .. } = part {
                        read(names, &toks.iter().collect::<Vec<_>>(), only_kinds, out);
                    }
                }
            }
        }
        let mut out = BTreeSet::new();
        read(self, &code.words(), code.only_kinds, &mut out);
        out
    }
}

/// Code as it is written, read into its words.
pub struct Code {
    chars: Vec<char>,
    pieces: Vec<Piece>,
    /// Whether its small names are its own, the fields of a record or of a view, and none of the file's.
    pub only_kinds: bool,
}

impl Code {
    /// The code of a declaration, or of a test. A text that is no code of Skelpy has no words, and is shown as it is.
    pub fn read(text: &str, only_kinds: bool) -> Code {
        Code { chars: text.chars().collect(), pieces: pieces(text).unwrap_or_default(), only_kinds }
    }

    fn words(&self) -> Vec<&Tok> {
        self.pieces.iter().filter_map(|piece| piece.tok.as_ref()).collect()
    }

    /// The text up to the body, `{`, that is in no other bracket, or up to a sign: the signature of a pure, and the name
    /// and the kind of a value.
    pub fn until(&self, sign: &str) -> String {
        let mut depth = 0;
        let end = self.pieces.iter().find(|piece| {
            let Some(Tok { kind: TokKind::Sym(one), .. }) = &piece.tok else { return false };
            if depth == 0 && one == sign {
                return true;
            }
            match one.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => depth -= 1,
                _ => {}
            }
            false
        });
        let to = end.map_or(self.chars.len(), |piece| piece.from);
        self.chars[..to].iter().collect::<String>().trim_end().to_string()
    }

    /// All of it on one line, without its comments: `pure size_of(grams: Int) -> Size`, however it is broken.
    pub fn on_a_line(&self) -> String {
        let mut out = String::new();
        let mut shown = 0;
        for piece in self.pieces.iter().filter(|piece| piece.tok.is_some()) {
            let between = &self.chars[shown..piece.from];
            let word: String = self.chars[piece.from..piece.to].iter().collect();
            let broken = between.contains(&'\n');
            if broken && word.starts_with([')', ']']) {
                out.truncate(out.trim_end_matches(',').len());
            } else if !(between.is_empty() || broken && out.ends_with(['(', '['])) {
                out.push(' ');
            }
            out.push_str(&word);
            shown = piece.to;
        }
        out
    }

    /// As HTML: its words told apart, and each name that `place` knows a link to it.
    pub fn html(&self, names: &Names, place: impl Fn(&str) -> Option<String>) -> String {
        let words = self.words();
        let mut out = String::new();
        let mut shown = 0;
        let mut word = 0;
        // Where the name that a link is open on ends, in words.
        let mut open = None;
        for piece in &self.pieces {
            out.push_str(&escaped(&self.chars[shown..piece.from]));
            shown = piece.to;
            let text = escaped(&self.chars[piece.from..piece.to]);
            let Some(tok) = &piece.tok else {
                let _ = write!(out, "<i>{text}</i>");
                continue;
            };
            if open.is_none()
                && let Some(named) = names.at(&words, word, self.only_kinds)
                && let Some(href) = place(&named.whole)
            {
                let _ = write!(out, "<a href=\"{}\">", escape(&href));
                open = Some(word + named.words);
            }
            // The word that says what is declared is one of the language only there.
            let starts = word == 0 || word == 1 && id(words.first().copied()) == Some("export");
            match &tok.kind {
                TokKind::Kw(_) => {
                    let _ = write!(out, "<b>{text}</b>");
                }
                TokKind::Id(_) if starts => {
                    let _ = write!(out, "<b>{text}</b>");
                }
                TokKind::Str { .. } | TokKind::Pattern(_) => {
                    let _ = write!(out, "<q>{text}</q>");
                }
                _ => out.push_str(&text),
            }
            word += 1;
            if open == Some(word) {
                out.push_str("</a>");
                open = None;
            }
        }
        out.push_str(&escaped(&self.chars[shown..]));
        out
    }
}

fn escaped(chars: &[char]) -> String {
    escape(&chars.iter().collect::<String>())
}

/// A text as HTML holds it, in an element or between the quotes of an attribute.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}
