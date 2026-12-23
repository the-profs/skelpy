//! The forms a language counts in: `one` table and the `other` tables of English, the `few` and the `many` of Polish,
//! by the rules of the Unicode CLDR for cardinal numbers. A number chooses its form by the digits it is shown with, so
//! `1` and `1.0` may choose two.

/// The names of the forms, as a file of texts writes them.
pub const FORMS: [&str; 6] = ["zero", "one", "two", "few", "many", "other"];

// What a rule reads of a number: its whole part, how many digits are after the point, and those digits as a number,
// with the zeros at their end and without.
struct Digits {
    i: u128,
    v: usize,
    f: u128,
    t: u128,
}

impl Digits {
    fn of(shown: &str) -> Option<Digits> {
        let shown = shown.strip_prefix('-').unwrap_or(shown);
        let (whole, after) = shown.split_once('.').unwrap_or((shown, ""));
        let read = |digits: &str| if digits.is_empty() { Some(0) } else { digits.parse::<u128>().ok() };
        Some(Digits { i: read(whole)?, v: after.len(), f: read(after)?, t: read(after.trim_end_matches('0'))? })
    }
}

/// The form of a language, `pl` or `pt-BR`, a number is counted in, by the digits it is shown with; `other` for a
/// language with no forms and for one not known.
#[must_use]
#[allow(clippy::too_many_lines, clippy::many_single_char_names)]
pub fn form(language: &str, shown: &str) -> &'static str {
    let Some(Digits { i, v, f, t }) = Digits::of(shown) else { return "other" };
    let whole = v == 0;
    // The number itself is whole, `1` and `1.0`, and equals `n`; its rest by `m` is in a range.
    let equals = |n: u128| t == 0 && i == n;
    let rest_in = |m: u128, from: u128, to: u128| t == 0 && (from..=to).contains(&(i % m));
    let whole_in = |m: u128, from: u128, to: u128| (from..=to).contains(&(i % m));
    let after_in = |m: u128, from: u128, to: u128| (from..=to).contains(&(f % m));
    // The millions of the Romance languages, `un milione di`.
    let millions = whole && i != 0 && i.is_multiple_of(1_000_000);
    let first =
        |rules: &[(&'static str, bool)]| rules.iter().find(|(_, holds)| *holds).map_or("other", |(form, _)| form);
    let base = language.split('-').next().unwrap_or(language);
    match base {
        "am" | "as" | "bn" | "doi" | "fa" | "gu" | "hi" | "kn" | "pcm" | "zu" => first(&[("one", i == 0 || equals(1))]),
        "ff" | "hy" | "kab" => first(&[("one", i <= 1)]),
        "ast" | "de" | "en" | "et" | "fi" | "fy" | "gl" | "ia" | "io" | "ji" | "lij" | "nl" | "sc" | "sv" | "sw"
        | "ur" | "yi" => first(&[("one", i == 1 && whole)]),
        "si" => first(&[("one", equals(0) || equals(1) || (i == 0 && f == 1))]),
        "ak" | "bho" | "guw" | "ln" | "mg" | "nso" | "pa" | "ti" | "wa" => first(&[("one", equals(0) || equals(1))]),
        "tzm" => first(&[("one", t == 0 && (i <= 1 || (11..=99).contains(&i)))]),
        "af" | "an" | "asa" | "az" | "bal" | "bem" | "bez" | "bg" | "brx" | "ce" | "cgg" | "chr" | "ckb" | "dv"
        | "ee" | "el" | "eo" | "eu" | "fo" | "fur" | "gsw" | "ha" | "haw" | "hu" | "jgo" | "jmc" | "ka" | "kaj"
        | "kcg" | "kk" | "kkj" | "kl" | "ks" | "ksb" | "ku" | "ky" | "lb" | "lg" | "mas" | "mgo" | "ml" | "mn"
        | "mr" | "nah" | "nb" | "nd" | "ne" | "nn" | "nnh" | "no" | "nr" | "ny" | "nyn" | "om" | "or" | "os"
        | "pap" | "ps" | "rm" | "rof" | "rwk" | "saq" | "sd" | "sdh" | "seh" | "sn" | "so" | "sq" | "ss" | "ssy"
        | "st" | "syr" | "ta" | "te" | "teo" | "tig" | "tk" | "tn" | "tr" | "ts" | "ug" | "uz" | "ve" | "vo"
        | "vun" | "wae" | "xh" | "xog" => first(&[("one", equals(1))]),
        "da" => first(&[("one", equals(1) || (t != 0 && i <= 1))]),
        "is" => {
            let ends = |n: u128| n % 10 == 1 && n % 100 != 11;
            first(&[("one", (t == 0 && ends(i)) || ends(t))])
        }
        "mk" => {
            let ends = |n: u128| n % 10 == 1 && n % 100 != 11;
            first(&[("one", (whole && ends(i)) || ends(f))])
        }
        "ceb" | "fil" | "tl" => {
            let not = |n: u128| !matches!(n % 10, 4 | 6 | 9);
            first(&[("one", (whole && ((1..=3).contains(&i) || not(i))) || (!whole && not(f)))])
        }
        "lv" | "prg" => first(&[
            ("zero", rest_in(10, 0, 0) || rest_in(100, 11, 19) || (v == 2 && after_in(100, 11, 19))),
            (
                "one",
                (rest_in(10, 1, 1) && !rest_in(100, 11, 11))
                    || (v == 2 && after_in(10, 1, 1) && !after_in(100, 11, 11))
                    || (v != 2 && after_in(10, 1, 1)),
            ),
        ]),
        "lag" => first(&[("zero", equals(0)), ("one", i <= 1)]),
        "ksh" => first(&[("zero", equals(0)), ("one", equals(1))]),
        "he" | "iw" => first(&[("one", (i == 1 && whole) || (i == 0 && !whole)), ("two", i == 2 && whole)]),
        "iu" | "naq" | "sat" | "se" | "sma" | "smi" | "smj" | "smn" | "sms" => {
            first(&[("one", equals(1)), ("two", equals(2))])
        }
        "shi" => first(&[("one", i == 0 || equals(1)), ("few", t == 0 && (2..=10).contains(&i))]),
        "mo" | "ro" => first(&[("one", i == 1 && whole), ("few", !whole || i == 0 || whole_in(100, 1, 19))]),
        "bs" | "hr" | "sh" | "sr" => {
            let one = |n: u128| n % 10 == 1 && n % 100 != 11;
            let few = |n: u128| (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100));
            first(&[("one", (whole && one(i)) || one(f)), ("few", (whole && few(i)) || few(f))])
        }
        "pt" if language.eq_ignore_ascii_case("pt-PT") => first(&[("one", i == 1 && whole), ("many", millions)]),
        "fr" | "pt" => first(&[("one", i <= 1), ("many", millions)]),
        "ca" | "it" | "scn" | "vec" => first(&[("one", i == 1 && whole), ("many", millions)]),
        "es" => first(&[("one", equals(1)), ("many", millions)]),
        "gd" => first(&[
            ("one", equals(1) || equals(11)),
            ("two", equals(2) || equals(12)),
            ("few", t == 0 && ((3..=10).contains(&i) || (13..=19).contains(&i))),
        ]),
        "sl" => first(&[
            ("one", whole && whole_in(100, 1, 1)),
            ("two", whole && whole_in(100, 2, 2)),
            ("few", !whole || whole_in(100, 3, 4)),
        ]),
        "dsb" | "hsb" => first(&[
            ("one", (whole && whole_in(100, 1, 1)) || after_in(100, 1, 1)),
            ("two", (whole && whole_in(100, 2, 2)) || after_in(100, 2, 2)),
            ("few", (whole && whole_in(100, 3, 4)) || after_in(100, 3, 4)),
        ]),
        "cs" | "sk" => first(&[("one", i == 1 && whole), ("few", (2..=4).contains(&i) && whole), ("many", !whole)]),
        "pl" => first(&[
            ("one", i == 1 && whole),
            ("few", whole && whole_in(10, 2, 4) && !whole_in(100, 12, 14)),
            ("many", whole),
        ]),
        "be" => first(&[
            ("one", rest_in(10, 1, 1) && !rest_in(100, 11, 11)),
            ("few", rest_in(10, 2, 4) && !rest_in(100, 12, 14)),
            ("many", t == 0),
        ]),
        "lt" => first(&[
            ("one", rest_in(10, 1, 1) && !rest_in(100, 11, 19)),
            ("few", rest_in(10, 2, 9) && !rest_in(100, 11, 19)),
            ("many", f != 0),
        ]),
        "ru" | "uk" => first(&[
            ("one", whole && whole_in(10, 1, 1) && !whole_in(100, 11, 11)),
            ("few", whole && whole_in(10, 2, 4) && !whole_in(100, 12, 14)),
            ("many", whole),
        ]),
        "br" => {
            let tens = |n: u128| matches!(i / 10 % 10, 1 | 7 | 9) && n == i % 10;
            first(&[
                ("one", rest_in(10, 1, 1) && !tens(1)),
                ("two", rest_in(10, 2, 2) && !tens(2)),
                ("few", (rest_in(10, 3, 4) || rest_in(10, 9, 9)) && !matches!(i / 10 % 10, 1 | 7 | 9)),
                ("many", t == 0 && i != 0 && i.is_multiple_of(1_000_000)),
            ])
        }
        "mt" => first(&[
            ("one", equals(1)),
            ("two", equals(2)),
            ("few", equals(0) || rest_in(100, 3, 10)),
            ("many", rest_in(100, 11, 19)),
        ]),
        "ga" => first(&[
            ("one", equals(1)),
            ("two", equals(2)),
            ("few", t == 0 && (3..=6).contains(&i)),
            ("many", t == 0 && (7..=10).contains(&i)),
        ]),
        "gv" => first(&[
            ("one", whole && whole_in(10, 1, 1)),
            ("two", whole && whole_in(10, 2, 2)),
            ("few", whole && matches!(i % 100, 0 | 20 | 40 | 60 | 80)),
            ("many", !whole),
        ]),
        "ar" | "ars" => first(&[
            ("zero", equals(0)),
            ("one", equals(1)),
            ("two", equals(2)),
            ("few", rest_in(100, 3, 10)),
            ("many", rest_in(100, 11, 99)),
        ]),
        "cy" => first(&[
            ("zero", equals(0)),
            ("one", equals(1)),
            ("two", equals(2)),
            ("few", equals(3)),
            ("many", equals(6)),
        ]),
        _ => "other",
    }
}

/// The forms a text of a language has to have, those its whole numbers up to two hundred are counted in and `other`;
/// and every one it may have, those of its fractions and its millions too, for which `other` stands when it is not
/// there.
#[must_use]
pub fn forms(language: &str) -> (Vec<&'static str>, Vec<&'static str>) {
    let chosen = |shown: &mut dyn Iterator<Item = String>| -> Vec<&'static str> {
        let found: Vec<&str> = shown.map(|shown| form(language, &shown)).collect();
        FORMS.into_iter().filter(|name| *name == "other" || found.contains(name)).collect()
    };
    let needed = chosen(&mut (0..=200).map(|n| n.to_string()));
    let some = ["0.1", "0.5", "1.0", "1.5", "2.3", "10.0", "0.21", "1000000"].map(str::to_string);
    let allowed = chosen(&mut (0..=200).map(|n| n.to_string()).chain(some));
    (needed, allowed)
}

#[cfg(test)]
mod tests {
    use super::{form, forms};

    #[test]
    fn a_number_chooses_its_form_as_its_language_counts() {
        let counted = |language: &str, numbers: &[&str]| numbers.iter().map(|n| form(language, n)).collect::<Vec<_>>();
        assert_eq!(counted("en", &["0", "1", "2", "1.0"]), ["other", "one", "other", "other"]);
        assert_eq!(counted("it", &["0", "1", "1000000"]), ["other", "one", "many"]);
        assert_eq!(counted("fr-CA", &["0", "1", "1.5", "2"]), ["one", "one", "one", "other"]);
        assert_eq!(counted("pt", &["0"]), ["one"]);
        assert_eq!(counted("pt-PT", &["0"]), ["other"]);
        assert_eq!(counted("pl", &["1", "2", "5", "12", "22", "1.5"]), ["one", "few", "many", "many", "few", "other"]);
        assert_eq!(counted("ru", &["1", "11", "21", "3", "0.5"]), ["one", "many", "one", "few", "other"]);
        assert_eq!(counted("ar", &["0", "1", "2", "3", "11", "100"]), ["zero", "one", "two", "few", "many", "other"]);
        assert_eq!(counted("ja", &["1"]), ["other"]);
        assert_eq!(forms("en"), (vec!["one", "other"], vec!["one", "other"]));
        assert_eq!(forms("it"), (vec!["one", "other"], vec!["one", "many", "other"]));
        assert_eq!(forms("pl").0, ["one", "few", "many", "other"]);
        assert_eq!(forms("ja"), (vec!["other"], vec!["other"]));
    }
}
