//! A text of a program. A copy of it is a count, as the state, a call that runs on it, and a window's copy each keep
//! theirs; and a long one that nothing else holds grows where it is, so a text a loop builds a piece at a time costs its
//! pieces, and not all it holds at each of them. A place in a text is counted in characters, and a long one knows where
//! each few of its characters start once it was asked, so one read a character at a time is gone through once.

use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

/// From how many bytes a text is kept with room to grow, and with its places. A shorter one, as most are, is its bytes
/// and nothing else, read straight from the value, copied when it is added to, and gone through for a place of it.
const GROWS: usize = 256;
/// Each how many characters a long text knows where one starts.
const EACH: usize = 64;

/// A text.
#[derive(Clone)]
pub struct Text(Held);

#[derive(Clone)]
enum Held {
    Short(Arc<str>),
    Long(Arc<Long>),
}

#[derive(Clone, Default)]
struct Long {
    text: String,
    places: OnceLock<Places>,
}

#[derive(Clone)]
struct Places {
    // How many characters it has.
    many: usize,
    // The byte that each `EACH`th character starts at, the first of them 0; empty when each character is a byte.
    starts: Box<[usize]>,
}

impl Long {
    fn places(&self) -> &Places {
        self.places.get_or_init(|| {
            if self.text.is_ascii() {
                return Places { many: self.text.len(), starts: Box::default() };
            }
            let mut starts = Vec::with_capacity(self.text.len() / EACH + 1);
            let mut many = 0;
            for (at, _) in self.text.char_indices() {
                if many % EACH == 0 {
                    starts.push(at);
                }
                many += 1;
            }
            Places { many, starts: starts.into() }
        })
    }
}

// The byte a place of a text starts at, or its end when it has fewer characters.
fn start_of(text: &str, place: usize) -> usize {
    text.char_indices().nth(place).map_or(text.len(), |(byte, _)| byte)
}

impl Text {
    /// Whether it grows where it is, as a long one that nothing else holds does.
    #[must_use]
    pub fn grows(&self) -> bool {
        matches!(&self.0, Held::Long(text) if Arc::strong_count(text) == 1)
    }

    /// How many characters it has.
    #[must_use]
    pub fn length(&self) -> usize {
        match &self.0 {
            Held::Short(text) => text.chars().count(),
            Held::Long(text) => text.places().many,
        }
    }

    /// The byte that the character at a place starts at, or the end of a text that has fewer.
    #[must_use]
    pub fn byte_of(&self, place: usize) -> usize {
        let text = match &self.0 {
            Held::Short(text) => return start_of(text, place),
            Held::Long(text) => text,
        };
        let Places { many, starts } = text.places();
        if place >= *many {
            return text.text.len();
        }
        let Some(from) = starts.get(place / EACH) else { return place };
        from + start_of(&text.text[*from..], place % EACH)
    }

    /// The place of the character that starts at a byte.
    #[must_use]
    pub fn place_of(&self, byte: usize) -> usize {
        let text = match &self.0 {
            Held::Short(text) => return text[..byte].chars().count(),
            Held::Long(text) => text,
        };
        let starts = &text.places().starts;
        let Some(before) = starts.partition_point(|start| *start <= byte).checked_sub(1) else { return byte };
        before * EACH + text.text[starts[before]..byte].chars().count()
    }

    /// Its bytes to add to, with room for so many more: its own when nothing else holds them, and a copy otherwise.
    #[must_use]
    pub fn into_string(self, more: usize) -> String {
        let copy = |text: &str| {
            let mut copy = String::with_capacity(text.len() + more);
            copy.push_str(text);
            copy
        };
        match self.0 {
            Held::Short(text) => copy(&text),
            Held::Long(text) => Arc::try_unwrap(text).map_or_else(|text| copy(&text.text), |text| text.text),
        }
    }
}

impl Deref for Text {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        match &self.0 {
            Held::Short(text) => text,
            Held::Long(text) => &text.text,
        }
    }
}

impl From<Arc<str>> for Text {
    fn from(text: Arc<str>) -> Text {
        if text.len() < GROWS { Text(Held::Short(text)) } else { Text::from(&*text) }
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Text {
        if text.len() < GROWS { Text(Held::Short(text.into())) } else { Text::from(text.to_string()) }
    }
}

impl From<String> for Text {
    fn from(text: String) -> Text {
        if text.len() < GROWS {
            return Text(Held::Short(text.into()));
        }
        Text(Held::Long(Arc::new(Long { text, places: OnceLock::new() })))
    }
}

impl From<&Text> for Arc<str> {
    fn from(text: &Text) -> Arc<str> {
        match &text.0 {
            Held::Short(text) => Arc::clone(text),
            Held::Long(text) => text.text.as_str().into(),
        }
    }
}

impl PartialOrd for Text {
    fn partial_cmp(&self, other: &Text) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Text {
    fn cmp(&self, other: &Text) -> Ordering {
        (**self).cmp(other)
    }
}

impl Hash for Text {
    fn hash<H: Hasher>(&self, state: &mut H) {
        (**self).hash(state);
    }
}

impl PartialEq for Text {
    #[inline]
    fn eq(&self, other: &Text) -> bool {
        **self == **other
    }
}

impl Eq for Text {}

impl std::fmt::Debug for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl std::fmt::Display for Text {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::{GROWS, Text};
    use crate::value::Value;

    // The places of a text are those a walk of its characters counts, in a long one as in a short one.
    #[test]
    fn a_place_of_a_long_text_is_the_one_its_characters_count() {
        let texts = ["", "abc", "é漢🦀", &"abc".repeat(100), &"aé漢🦀".repeat(100), &"é".repeat(128)];
        for text in texts {
            let held = Text::from(text);
            let bytes: Vec<usize> = text.char_indices().map(|(byte, _)| byte).chain([text.len()]).collect();
            assert_eq!(held.length(), bytes.len() - 1);
            for (place, byte) in bytes.iter().enumerate() {
                assert_eq!((held.byte_of(place), held.place_of(*byte)), (*byte, place), "{text:.12} at {place}");
            }
            assert_eq!((held.byte_of(bytes.len()), held.byte_of(usize::MAX)), (text.len(), text.len()));
        }
    }

    #[test]
    fn a_text_is_two_words_and_a_value_three() {
        assert_eq!((size_of::<Text>(), size_of::<Value>()), (16, 24));
    }

    #[test]
    fn a_long_text_nothing_else_holds_grows_where_it_is_and_one_that_is_shared_is_copied() {
        let long = "a".repeat(GROWS);
        let grown = |text: Text, more: &str| {
            let mut all = text.into_string(more.len());
            all.push_str(more);
            Text::from(all)
        };
        let text = grown(Text::from(long.clone()), "b");
        let at = text.as_ptr();
        let text = grown(text, "c");
        assert_eq!((&*text, text.as_ptr()), (&*format!("{long}bc"), at));
        let kept = text.clone();
        let text = grown(text, "d");
        assert_eq!((&*kept, &*text), (&*format!("{long}bc"), &*format!("{long}bcd")));
        // Two of the same bytes are the same text, however each is kept.
        assert_eq!(Text::from(long.as_str()), Text::from(long));
    }
}
