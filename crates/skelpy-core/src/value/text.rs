//! A text of a program. A copy of it is a count, as the state, a call that runs on it, and a window's copy each keep
//! theirs; and a long one that nothing else holds grows where it is, so a text a loop builds a piece at a time costs its
//! pieces, and not all it holds at each of them.

use std::cmp::Ordering;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

/// From how many bytes a text is kept with room to grow. A shorter one, as most are, is its bytes and nothing else, read
/// straight from the value, and copied when it is added to.
const GROWS: usize = 256;

/// A text.
#[derive(Clone)]
pub struct Text(Held);

#[derive(Clone)]
enum Held {
    Short(Arc<str>),
    Long(Arc<String>),
}

impl Text {
    /// Whether it grows where it is, as a long one that nothing else holds does.
    #[must_use]
    pub fn grows(&self) -> bool {
        matches!(&self.0, Held::Long(text) if Arc::strong_count(text) == 1)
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
            Held::Long(text) => Arc::try_unwrap(text).unwrap_or_else(|text| copy(&text)),
        }
    }
}

impl Deref for Text {
    type Target = str;

    #[inline]
    fn deref(&self) -> &str {
        match &self.0 {
            Held::Short(text) => text,
            Held::Long(text) => text,
        }
    }
}

impl From<Arc<str>> for Text {
    fn from(text: Arc<str>) -> Text {
        Text(Held::Short(text))
    }
}

impl From<&str> for Text {
    fn from(text: &str) -> Text {
        Text(Held::Short(text.into()))
    }
}

impl From<String> for Text {
    fn from(text: String) -> Text {
        Text(if text.len() < GROWS { Held::Short(text.into()) } else { Held::Long(Arc::new(text)) })
    }
}

impl From<&Text> for Arc<str> {
    fn from(text: &Text) -> Arc<str> {
        match &text.0 {
            Held::Short(text) => Arc::clone(text),
            Held::Long(text) => text.as_str().into(),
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
