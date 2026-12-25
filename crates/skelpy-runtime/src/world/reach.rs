//! Which windows what the commits wrote reaches. In a program with a tenant a window reads the rows of the organisation it
//! is in, and of no other: so what a call inside one organisation wrote of its rows is nothing to the windows of the
//! others, which are not asked what changed for them. Only the windows in no organisation read rows of any.

use skelpy_core::map::{Map, Set};
use skelpy_core::value::Value;
use std::collections::VecDeque;
use std::sync::Arc;

/// The names of what changed, each once, in the order they first did.
pub(crate) type Names = Arc<[Arc<str>]>;

/// An organisation, by its `id`.
pub(crate) type Organisation = [u8; 16];

/// So many commits are known by the organisation they ran inside: a window that was told of none of them, as one that
/// slept, is told of what they wrote wherever they ran.
const KNOWN: usize = 4096;

/// The organisation each of the last commits of this process ran inside, by its number in the log.
#[derive(Default)]
pub(crate) struct Inside(VecDeque<(i64, Organisation)>);

impl Inside {
    /// A commit ran inside an organisation, whose rows alone it wrote of every collection kept apart by organisation.
    pub(crate) fn note(&mut self, seq: i64, organisation: &Value) {
        let Value::Id(organisation) = organisation else { return };
        if self.0.len() >= KNOWN {
            self.0.pop_front();
        }
        self.0.push_back((seq, *organisation));
    }

    /// The organisation a commit ran inside: none for one that ran in none, or that is not known.
    pub(crate) fn of(&self, seq: i64) -> Option<Organisation> {
        let at = self.0.binary_search_by_key(&seq, |(seq, _)| *seq).ok()?;
        Some(self.0[at].1)
    }
}

/// The names some commits wrote, by the windows each reaches.
#[derive(Default)]
pub(crate) struct Reached {
    // Each name, with the organisations whose rows alone the commits wrote of it: none when one wrote more.
    written: Vec<(Arc<str>, Option<Set<Organisation>>)>,
    every: Names,
    others: Names,
    inside: Map<Organisation, Names>,
}

impl Reached {
    /// A commit wrote a name: of the rows of one organisation, or of what any window may read.
    pub(crate) fn wrote(&mut self, name: &Arc<str>, inside: Option<Organisation>) {
        let at = self.written.iter().position(|(held, _)| held == name).unwrap_or_else(|| {
            self.written.push((name.clone(), Some(Set::default())));
            self.written.len() - 1
        });
        match (&mut self.written[at].1, inside) {
            (Some(organisations), Some(organisation)) => {
                organisations.insert(organisation);
            }
            (organisations, _) => *organisations = None,
        }
    }

    /// Once each commit said what it wrote: the names that reach each window, made once for all of them.
    pub(crate) fn settled(mut self) -> Reached {
        let named = |reaches: &dyn Fn(&Option<Set<Organisation>>) -> bool| -> Names {
            self.written.iter().filter(|(_, inside)| reaches(inside)).map(|(name, _)| name.clone()).collect()
        };
        let (every, others) = (named(&|_| true), named(&|inside| inside.is_none()));
        let mut inside: Map<Organisation, Names> = Map::default();
        for organisation in self.written.iter().filter_map(|(_, inside)| inside.as_ref()).flatten() {
            inside
                .entry(*organisation)
                .or_insert_with(|| named(&|inside| inside.as_ref().is_none_or(|inside| inside.contains(organisation))));
        }
        (self.every, self.others, self.inside) = (every, others, inside);
        self
    }

    /// Every name they wrote.
    pub(crate) fn every(&self) -> &Names {
        &self.every
    }

    /// Those that reach a window in this organisation, or in none.
    pub(crate) fn inside(&self, organisation: Option<&Value>) -> &Names {
        match organisation {
            Some(Value::Id(organisation)) => self.inside.get(organisation).unwrap_or(&self.others),
            _ => &self.every,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Inside, KNOWN, Reached};
    use skelpy_core::value::Value;
    use std::sync::Arc;

    fn organisation(n: u8) -> Value {
        Value::Id([n; 16])
    }

    #[test]
    fn what_a_commit_wrote_inside_an_organisation_reaches_its_windows_and_those_in_none() {
        let mut reached = Reached::default();
        let (rows, stock, both): (Arc<str>, Arc<str>, Arc<str>) = ("rows".into(), "stock".into(), "both".into());
        reached.wrote(&rows, Some([1; 16]));
        reached.wrote(&both, Some([1; 16]));
        reached.wrote(&stock, None);
        // A name one commit wrote of an organisation, and another of what any window reads.
        reached.wrote(&both, None);
        reached.wrote(&rows, Some([2; 16]));
        let reached = reached.settled();
        assert_eq!(**reached.every(), [rows.clone(), both.clone(), stock.clone()]);
        assert_eq!(**reached.inside(None), [rows.clone(), both.clone(), stock.clone()]);
        assert_eq!(**reached.inside(Some(&organisation(1))), [rows.clone(), both.clone(), stock.clone()]);
        assert_eq!(**reached.inside(Some(&organisation(2))), [rows, both.clone(), stock.clone()]);
        assert_eq!(**reached.inside(Some(&organisation(3))), [both, stock]);
    }

    // The organisation of a commit is known while it is among the last, and none is said for one that is not.
    #[test]
    fn the_last_commits_are_known_by_their_organisation() {
        let mut inside = Inside::default();
        let last = i64::try_from(KNOWN).expect("a number") + 10;
        for seq in (0..last).filter(|seq| seq % 3 != 1) {
            inside.note(seq, &organisation(u8::try_from(seq % 5).expect("a number")));
        }
        assert_eq!(inside.of(last), None);
        for seq in last - 100..last {
            let known = (seq % 3 != 1).then(|| [u8::try_from(seq % 5).expect("a number"); 16]);
            assert_eq!(inside.of(seq), known, "{seq}");
        }
        for seq in 0..i64::try_from(KNOWN).expect("a number") * 2 {
            inside.note(last + seq, &organisation(1));
        }
        assert_eq!((inside.of(0), inside.of(last)), (None, None));
    }
}
