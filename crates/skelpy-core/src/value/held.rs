//! A tag of an enum with the values it holds, `Circle(2.0)` and `Rect(3.0, 4.0)`: its name and its values in one
//! allocation, as a record is held (`rec`). A tag that holds nothing is a `Value::Tag`.

use super::Value;
use super::rec::Depth;
use std::sync::Arc;
use triomphe::ThinArc;

/// A tag with the values it holds, one or more, in order.
#[derive(Clone)]
pub struct Held(ThinArc<Head, Value>);

struct Head {
    tag: Arc<str>,
    depth: Depth,
}

impl Held {
    /// A tag, and the values it holds.
    #[must_use]
    pub fn new(tag: Arc<str>, values: impl ExactSizeIterator<Item = Value>) -> Held {
        Held(ThinArc::from_header_and_iter(Head { tag, depth: Depth::default() }, values))
    }

    /// Its name, `Circle` or `shapes.Circle`.
    #[must_use]
    pub fn tag(&self) -> &Arc<str> {
        &self.0.header.header.tag
    }

    /// The values it holds, in order.
    #[must_use]
    pub fn values(&self) -> &[Value] {
        &self.0.slice
    }

    /// The same tag, holding these.
    #[must_use]
    pub fn with_values(&self, values: impl ExactSizeIterator<Item = Value>) -> Held {
        Held::new(self.tag().clone(), values)
    }

    /// Each value it holds, by its place, taken out when nothing else holds the tag, and copied when something does.
    pub fn each(mut self, mut to: impl FnMut(usize, Value)) {
        let taken = self.0.with_arc_mut(|held| {
            let own = triomphe::Arc::get_mut(held)?;
            own.slice_mut().iter_mut().enumerate().for_each(|(n, value)| to(n, std::mem::take(value)));
            Some(())
        });
        if taken.is_none() {
            self.values().iter().enumerate().for_each(|(n, value)| to(n, value.clone()));
        }
    }

    /// How many levels it nests, itself one (`Value::depth_within`).
    pub fn depth_within(&self, left: &mut usize) -> Option<usize> {
        self.0.header.header.depth.within(self.values(), left)
    }

    /// Whether two are the same in memory, so they are equal without reading them.
    #[must_use]
    pub fn ptr_eq(a: &Held, b: &Held) -> bool {
        a.0.ptr() == b.0.ptr()
    }
}

impl PartialEq for Held {
    fn eq(&self, other: &Held) -> bool {
        Held::ptr_eq(self, other) || (self.tag() == other.tag() && self.values() == other.values())
    }
}

impl std::fmt::Debug for Held {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Held").field("tag", self.tag()).field("values", &self.values()).finish()
    }
}
