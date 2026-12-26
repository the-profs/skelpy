//! The patterns of a program: what they find, held against the crate `regex` on patterns and texts drawn at random, and
//! what is said of one that is wrong.

use regex::Regex;
use skelpy_core::pattern::Pattern;
use skelpy_core::text::is_space;

/// Numbers drawn one after another from a seed.
struct Draw(u64);

impl Draw {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn of<'a>(&mut self, all: &[&'a str]) -> &'a str {
        all[usize::try_from(self.below(all.len() as u64)).expect("a place")]
    }

    fn part(&mut self, deep: u32) -> String {
        const ONES: &[&str] = &[
            "a",
            "a",
            "b",
            "b",
            "c",
            "é",
            "É",
            "_",
            "1",
            " ",
            ".",
            "\\n",
            "\\w",
            "\\W",
            "[ab]",
            "[^a]",
            "[^\\w]",
            "[a-cé]",
            "\\p{L}",
            "\\p{Lu}",
            "\\p{N}",
            "\\P{Ll}",
            "\\.",
            "[\\p{P}1]",
            "日",
            "[^\\n日]",
        ];
        const PLACES: &[&str] = &["^", "$", "\\b", "\\B"];
        const TIMES: &[&str] =
            &["*", "*", "+", "+", "?", "?", "*?", "+?", "??", "{2}", "{0,2}", "{1,3}?", "{2,}", "{0,}?"];
        match self.below(if deep == 0 { 9 } else { 20 }) {
            0..=7 => self.of(ONES).to_owned(),
            8 => self.of(PLACES).to_owned(),
            9..=11 => format!("({})", self.either(deep - 1)),
            12 => format!("(?:{})", self.either(deep - 1)),
            13..=15 => format!("{}{}", self.of(ONES), self.of(TIMES)),
            16 | 17 => format!("({}){}", self.either(deep - 1), self.of(TIMES)),
            _ => format!("(?:{}){}", self.either(deep - 1), self.of(TIMES)),
        }
    }

    fn either(&mut self, deep: u32) -> String {
        let n = if self.below(3) == 0 { 2 + self.below(2) } else { 1 };
        let ways: Vec<String> =
            (0..n).map(|_| (0..self.below(4)).map(|_| self.part(deep)).collect::<String>()).collect();
        ways.join("|")
    }

    fn pattern(&mut self) -> String {
        let flags = self.of(&["", "", "", "(?i)", "(?m)", "(?s)", "(?ims)"]);
        format!("{flags}{}", self.either(3))
    }

    fn text(&mut self, most: u64) -> String {
        const PIECES: &[&str] =
            &["a", "a", "a", "b", "b", "ab", "c", "é", "É", "A", "B", "_", "1", " ", "\n", ".", "日", "😀"];
        (0..self.below(most)).map(|_| self.of(PIECES)).collect()
    }
}

/// More steps than any of these takes.
const LEFT: u64 = u64::MAX;

/// Where each match is, and what each of its groups takes.
type Found = Vec<(usize, usize, Vec<Option<String>>)>;

fn found(pattern: &Pattern, text: &str) -> Found {
    let mut all = Vec::new();
    let read = pattern.each(text, &mut LEFT.clone(), |found| {
        all.push((found.start, found.end, found.groups().map(|group| group.map(str::to_owned)).collect()));
        true
    });
    assert_eq!(read, Ok(()));
    all
}

fn meant(pattern: &Regex, text: &str) -> Found {
    pattern
        .captures_iter(text)
        .map(|found| {
            let whole = found.get(0).expect("a match");
            let groups = found.iter().skip(1).map(|group| group.map(|group| group.as_str().to_owned())).collect();
            (whole.start(), whole.end(), groups)
        })
        .collect()
}

#[test]
fn a_pattern_finds_what_the_crate_regex_does() {
    let drawn = std::env::var("SKELPY_DRAWN").ok().and_then(|n| n.parse().ok()).unwrap_or(600);
    let mut draw = Draw(0x9e37_79b9_7f4a_7c15);
    for n in 0..drawn {
        let source = draw.pattern();
        let anywhere = Pattern::read(&source, false).unwrap_or_else(|wrong| panic!("{source:?}: {wrong:?}"));
        let whole = Pattern::read(&source, true).expect("the same pattern");
        let regex = Regex::new(&source).expect("a pattern of the crate");
        let (flags, rest) = match source.strip_prefix("(?").and_then(|rest| rest.split_once(')')) {
            Some((flags, rest)) if !flags.contains(':') => (format!("(?{flags})"), rest),
            _ => (String::new(), source.as_str()),
        };
        let regex_whole = Regex::new(&format!("{flags}\\A(?:{rest})\\z")).expect("a pattern of the crate");
        // A text now and then of many pieces.
        for size in [8, 8, 8, 20, 60, if n % 50 == 0 { 6_000 } else { 100 }] {
            let text = draw.text(size);
            assert_eq!(found(&anywhere, &text), meant(&regex, &text), "{source:?} in {text:?}");
            assert_eq!(anywhere.is_in(&text, &mut LEFT.clone()), Ok(regex.is_match(&text)), "{source:?} in {text:?}");
            assert_eq!(
                whole.is_in(&text, &mut LEFT.clone()),
                Ok(regex_whole.is_match(&text)),
                "{source:?} of all of {text:?}"
            );
        }
    }
}

// Where a pattern is wrong, counted in characters, and what is said of it.
fn wrong(source: &str) -> (usize, String) {
    let mistake = Pattern::read(source, false).err().unwrap_or_else(|| panic!("{source:?} reads"));
    assert!(
        mistake.help.is_some() || mistake.reason.contains(" goes from ") || mistake.reason.len() > 30,
        "{source:?}"
    );
    (mistake.at, mistake.reason)
}

#[test]
fn a_wrong_pattern_is_said_where_it_is() {
    let all = [
        ("é(a", 1, "a ( in a pattern is not closed"),
        ("a)", 1, "a ) in a pattern closes nothing"),
        ("a|*", 2, "a * in a pattern has nothing to repeat"),
        ("+a", 0, "a + in a pattern has nothing to repeat"),
        ("a**", 2, "a repetition in a pattern is not repeated itself"),
        ("a{2}{3}", 4, "a repetition in a pattern is not repeated itself"),
        ("a{x}", 1, "a { in a pattern says how many times, as {3}, {2,}, or {2,5}"),
        ("a{2", 1, "a { in a pattern says how many times, as {3}, {2,}, or {2,5}"),
        ("a{3,2}", 1, "{3,2} in a pattern goes from more times to fewer"),
        ("a{0}", 1, "{0} in a pattern leaves nothing of the part before it"),
        ("a{1001}", 2, "a pattern repeats a part 1000 times at most"),
        ("(a{100}){100}", 0, "a pattern is of 2000 parts at most, and this one is of 10100"),
        ("^*", 1, "a place in a pattern is not repeated"),
        ("[a", 0, "a [ in a pattern is not closed"),
        ("b[]", 1, "a set of a pattern is empty"),
        ("[a[b]", 2, "a [ in a set of a pattern is written \\["),
        ("[z-a]", 1, "z-a in a set of a pattern goes backward"),
        ("[\\d-z]", 1, "a range of a set goes from one character to another"),
        ("[a-\\d]", 1, "a range of a set goes from one character to another"),
        ("a\\", 1, "a pattern ends with a \\"),
        ("a\\q", 1, "\\q is not an escape of a pattern"),
        ("(a)\\1", 3, "\\1 is not an escape of a pattern"),
        ("\\u{110000}", 0, "a character by its number is written \\u{e9}, up to \\u{10ffff}"),
        ("\\u{}", 0, "a character by its number is written \\u{e9}, up to \\u{10ffff}"),
        ("a(?i)b", 1, "a flag of a pattern is not at its start"),
        ("(?x)a", 2, "(?x) is not a flag of a pattern"),
        ("a(?=b)", 1, "a pattern does not look ahead or behind"),
        ("(?<!a)b", 0, "a pattern does not look ahead or behind"),
        ("(?<year>a)", 0, "a group of a pattern has no name"),
        ("(?P<year>a)", 0, "a group of a pattern has no name"),
        ("(?>a)", 0, "a group of a pattern starts with ( or with (?:"),
    ];
    for (source, at, reason) in all {
        assert_eq!(wrong(source), (at, reason.to_owned()), "{source:?}");
    }
    assert!(wrong("\\p{Greek}").1.starts_with("a kind of character of a pattern is one of "));
    assert_eq!(wrong(&"(".repeat(51)), (50, "a group of a pattern is in others 50 deep at most".to_owned()));
    Pattern::read(&format!("{}a{}", "(".repeat(50), ")".repeat(50)), false).expect("fifty deep");
    Pattern::read("a{1000}", false).expect("a thousand times");
}

// The characters that both know, one after another: the crate may know an older Unicode, where a letter, or the letter it
// is in the other case, is none yet, and where `ʕ` is still a small one.
fn all_known() -> String {
    let known = Regex::new(r"\A\P{Cn}+\z").expect("a pattern of the crate");
    let mut at = [0; 4];
    ('\0'..=char::MAX)
        .filter(|c| *c != 'ʕ' && known.is_match(c.encode_utf8(&mut at)))
        .filter(|c| known.is_match(&c.to_lowercase().chain(c.to_uppercase()).collect::<String>()))
        .collect()
}

// Which characters a pattern of one takes is what the crate says of the same one.
fn takes_the_same(all: &str, source: &str, same: &str) {
    let pattern = Pattern::read(source, false).expect("a pattern");
    let regex = Regex::new(same).expect("a pattern of the crate");
    let mut taken = Vec::new();
    let read = pattern.each(all, &mut LEFT.clone(), |found| {
        taken.push(found.start);
        true
    });
    assert_eq!(read, Ok(()));
    let meant: Vec<usize> = regex.find_iter(all).map(|found| found.start()).collect();
    let differs = taken.iter().zip(&meant).position(|(taken, meant)| taken != meant);
    let at = differs.map(|n| (all[taken[n]..].chars().next(), all[meant[n]..].chars().next()));
    assert_eq!((at, taken.len()), (None, meant.len()), "{source}: the first it takes, and the first it is to take");
}

#[test]
fn a_kind_of_character_and_a_letter_in_any_case_are_what_unicode_says() {
    let all = all_known();
    for kind in ["\\p{L}", "\\p{Lu}", "\\p{Ll}", "\\p{M}", "\\p{N}", "\\p{Nd}", "\\p{P}", "\\p{S}", "\\w", "\\W"] {
        takes_the_same(&all, kind, kind);
    }
    for kind in ["k", "ß", "s", "σ", "É", "[a-z]", "[^k]", "\\p{Lu}", "\\p{Ll}", "[α-ω]", "ǆ", "İ", "ı", "[^\\p{Lu}]"]
    {
        let kind = format!("(?i){kind}");
        takes_the_same(&all, &kind, &kind);
    }
    // The two that a program has its own of: the digits a number is read from, and the spaces `trim` takes away.
    takes_the_same(&all, "\\d", "[0-9]");
    let spaces: String = all.chars().filter(|c| is_space(*c)).collect();
    takes_the_same(&all, "\\s", &format!("[{spaces}]"));
}

#[test]
fn a_pattern_is_looked_for_in_steps_that_grow_with_the_text_alone() {
    let steps = |source: &str, text: &str| {
        let mut left = LEFT;
        Pattern::read(source, false).expect("a pattern").is_in(text, &mut left).expect("steps enough");
        LEFT - left
    };
    // Each of these takes a time without end where a pattern is tried one way after another.
    for source in ["(a+)+$", "(a|a)*$", "(a|aa)+$", "(.*a){12}$", "^(([a-z])+.)+[A-Z]([a-z])+$"] {
        let [short, long] = [20_000, 40_000].map(|n| steps(source, &format!("{}!", "a".repeat(n))));
        assert!(long <= 2 * short + 1_000, "{source}: {short} steps, then {long}");
    }
}

#[test]
fn a_pattern_stops_where_its_steps_end() {
    let text = "ab ".repeat(50_000);
    let pattern = Pattern::read(r"(\w+) (\w+)x", false).expect("a pattern");
    let mut left = 100;
    assert!(pattern.is_in(&text, &mut left).is_err());
    assert!(pattern.each(&text, &mut 100, |_| true).is_err());
    // It is whole again for the next text.
    assert_eq!(pattern.is_in("ab abx", &mut LEFT.clone()), Ok(true));
}

// One found only where a text starts, or that is all of it, is told from its first characters when it takes so many at
// most, however long the text is.
#[test]
fn a_pattern_of_so_many_characters_at_the_start_reads_no_more_of_a_text() {
    let text = "ab3 ".repeat(250_000);
    let asked = |source: &str, whole: bool| {
        let mut left = LEFT;
        let found = Pattern::read(source, whole).expect("a pattern").is_in(&text, &mut left).expect("steps enough");
        (found, LEFT - left < 100)
    };
    for (source, whole, found) in [
        ("^b", false, false),
        ("^ab", false, true),
        (r"^(\w{1,3}|\d)\b", false, true),
        (r"^\w{2}\b", false, false),
        ("^ab3 $", false, false),
        ("(?:^a|^b)b", false, true),
        (r"\w{3}", true, false),
        ("ab3 ", true, false),
        ("", true, false),
    ] {
        assert_eq!(asked(source, whole), (found, true), "{source} of {}", if whole { "all" } else { "a part" });
    }
    let mut ends = Vec::new();
    let each = Pattern::read("^ab", false).expect("a pattern").each(&text, &mut 100, |it| {
        ends.push((it.start, it.end));
        true
    });
    assert_eq!((each, ends), (Ok(()), vec![(0, 2)]));
}
