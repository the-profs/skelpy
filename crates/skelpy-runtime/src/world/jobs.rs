//! The jobs of `after` without a key that wait, in the order they were sent, with when the first of them is due: a server
//! asks it at the end of each turn, and the jobs that wait are read again only once one came, went, or was put off.

use skelpy_core::log::event::PendingJob;
use std::cell::Cell;
use std::ops::{Deref, DerefMut};

/// The jobs that wait, read as a list. What changes them, through `DerefMut`, has the first of them found again.
#[derive(Default)]
pub(crate) struct Jobs {
    held: Vec<PendingJob>,
    // When the first is due, none when none waits; and whether it was found since the last change.
    first: Cell<Option<i64>>,
    found: Cell<bool>,
}

impl Jobs {
    /// When the first job is due; none when none waits.
    pub(crate) fn first_due(&self) -> Option<i64> {
        if !self.found.replace(true) {
            self.first.set(self.held.iter().map(|job| job.at).min());
        }
        self.first.get()
    }
}

impl From<Vec<PendingJob>> for Jobs {
    fn from(held: Vec<PendingJob>) -> Jobs {
        Jobs { held, ..Jobs::default() }
    }
}

impl Deref for Jobs {
    type Target = Vec<PendingJob>;

    fn deref(&self) -> &Vec<PendingJob> {
        &self.held
    }
}

impl DerefMut for Jobs {
    fn deref_mut(&mut self) -> &mut Vec<PendingJob> {
        self.found.set(false);
        &mut self.held
    }
}

#[cfg(test)]
mod tests {
    use super::{Jobs, PendingJob};
    use skelpy_core::log::event::{apply_schedule, forgot_op, record};
    use skelpy_core::value::Value;

    // A job as an event sends one, due at a time.
    fn sent(at: i64) -> PendingJob {
        let after = record(vec![
            ("op", Value::text("after")),
            ("name", Value::text("work")),
            ("args", Value::List(vec![Value::Int(at)].into())),
            ("at", Value::Int(at)),
        ]);
        apply_schedule(&vec![forgot_op(&[]), after].into(), Vec::new(), None, 1).remove(0)
    }

    #[test]
    fn the_first_job_due_is_found_again_after_each_change() {
        let mut jobs = Jobs::default();
        assert_eq!(jobs.first_due(), None);
        for at in [30, 10, 20] {
            jobs.push(sent(at));
        }
        assert_eq!(jobs.first_due(), Some(10));
        jobs[1].at = 40;
        assert_eq!((jobs.first_due(), jobs.first_due()), (Some(20), Some(20)));
        jobs.retain(|job| job.at != 20);
        assert_eq!((jobs.first_due(), jobs.len()), (Some(30), 2));
        assert_eq!(Jobs::from(Vec::new()).first_due(), None);
    }
}
