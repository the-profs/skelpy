//! A record as it is held in memory: the values of its fields in one allocation, after a shape, the names of its fields
//! in order and its type, which every record of the same names shares. A row of a collection is then one block the
//! processor reads whole, a field is found by its place among names it already holds, and a copy of a record copies
//! its values and none of its names.

use super::{Value, deepest};
use std::cell::RefCell;
use std::hash::{BuildHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use triomphe::ThinArc;

/// What records of one kind share: the names of their fields in order, and their type with its version.
#[derive(Debug)]
pub struct Shape {
    names: Box<[Arc<str>]>,
    ty: Option<(Arc<str>, i64)>,
}

impl PartialEq for Shape {
    fn eq(&self, other: &Shape) -> bool {
        std::ptr::eq(self, other) || (self.ty == other.ty && self.names == other.names)
    }
}

// The shapes made on this thread, by the hash of their names and type: a shape is made once for its names, and every
// record of them shares it. Shapes of another thread are equal to these by their names, and are not shared with them.
thread_local! {
    static SHAPES: RefCell<Shapes> = RefCell::new(Shapes::default());
}

#[derive(Default)]
struct Shapes {
    by_hash: crate::map::Map<u64, Vec<Arc<Shape>>>,
    count: usize,
}

/// The most shapes a thread keeps to share: a program has as many as the kinds of its records, and values from outside
/// a few more; past it the cache starts again, and shapes made before stay with the records that hold them.
const SHAPES_KEPT: usize = 4096;

fn hash_of<'n>(names: impl Iterator<Item = &'n str>, ty: Option<&(Arc<str>, i64)>) -> u64 {
    let mut hasher = foldhash::fast::FixedState::with_seed(0x5ce1_9b0a).build_hasher();
    for name in names {
        name.hash(&mut hasher);
    }
    ty.hash(&mut hasher);
    hasher.finish()
}

impl Shape {
    /// The shape of these names in order and this type, shared with every record of the same on this thread.
    #[must_use]
    pub fn of(names: &[&Arc<str>], ty: Option<&(Arc<str>, i64)>) -> Arc<Shape> {
        Shape::shared(&names.iter().map(|name| &***name), ty, || names.iter().map(|name| (*name).clone()).collect())
    }

    // The shape of these names in order and this type, found among those of this thread by the names as they are
    // written: `held` makes them names a shape holds, which is asked only the first time, when no shape of them is
    // there.
    fn shared<'n>(
        names: &(impl ExactSizeIterator<Item = &'n str> + Clone),
        ty: Option<&(Arc<str>, i64)>,
        held: impl FnOnce() -> Box<[Arc<str>]>,
    ) -> Arc<Shape> {
        let hash = hash_of(names.clone(), ty);
        SHAPES.with_borrow_mut(|shapes| {
            if let Some(found) = shapes.by_hash.get(&hash).and_then(|bucket| {
                bucket.iter().find(|shape| {
                    shape.ty.as_ref() == ty
                        && shape.names.len() == names.len()
                        && shape.names.iter().zip(names.clone()).all(|(held, name)| **held == *name)
                })
            }) {
                return found.clone();
            }
            if shapes.count >= SHAPES_KEPT {
                shapes.by_hash.clear();
                shapes.count = 0;
            }
            let shape = Arc::new(Shape { names: held(), ty: ty.cloned() });
            shapes.by_hash.entry(hash).or_default().push(shape.clone());
            shapes.count += 1;
            shape
        })
    }

    /// The names of the fields, in order.
    #[must_use]
    pub fn names(&self) -> &[Arc<str>] {
        &self.names
    }

    /// The type and its version, `Order@2`, or none.
    #[must_use]
    pub fn ty(&self) -> &Option<(Arc<str>, i64)> {
        &self.ty
    }

    /// The place of a field, by its name: the first of that name.
    #[must_use]
    pub fn position(&self, name: &str) -> Option<usize> {
        self.names.iter().position(|held| **held == *name)
    }
}

/// A record: the values of its fields in order, after the shape that names them.
#[derive(Clone)]
pub struct Rec(ThinArc<Head, Value>);

// What a record keeps before its values: its shape, and how deep it nests.
struct Head {
    shape: Arc<Shape>,
    depth: Depth,
}

/// How deep what holds values nests, worked out the first time it is asked, and 0 before: a value made of others that
/// know their own is then as deep as the deepest of them, without a walk of what they hold.
#[derive(Default)]
pub(super) struct Depth(AtomicUsize);

impl Depth {
    /// How many levels what holds these nests, itself one (`Value::depth_within`).
    pub(super) fn within(&self, values: &[Value], left: &mut usize) -> Option<usize> {
        let depth = self.0.load(Ordering::Relaxed);
        if depth > 0 {
            return Some(depth);
        }
        let depth = 1 + deepest(values, left)?;
        self.0.store(depth, Ordering::Relaxed);
        Some(depth)
    }
}

impl Rec {
    /// A record of fields in order, with a type's name and its version or without.
    #[must_use]
    #[allow(clippy::needless_pass_by_value, reason = "the type is the shape's when it is the first of its names")]
    pub fn new(fields: Vec<(Arc<str>, Value)>, ty: Option<(Arc<str>, i64)>) -> Rec {
        let names: Vec<&Arc<str>> = fields.iter().map(|(name, _)| name).collect();
        let shape = Shape::of(&names, ty.as_ref());
        Rec::of(shape, fields.into_iter().map(|(_, value)| value))
    }

    /// A record without a type, its fields in the order of their names, as the log writes the records it makes.
    #[must_use]
    pub fn sorted(fields: Vec<(Arc<str>, Value)>) -> Rec {
        Rec::sorted_as(fields, None)
    }

    /// The same of fields named as the code writes them: a name is made one a record holds only the first time a
    /// record of these names is made, since the shape they share holds them after.
    #[must_use]
    pub fn named(mut fields: Vec<(&str, Value)>) -> Rec {
        fields.sort_by(|a, b| crate::text::order(a.0, b.0));
        let names = fields.iter().map(|(name, _)| *name);
        let shape = Shape::shared(&names, None, || names.clone().map(Arc::from).collect());
        Rec::of(shape, fields.into_iter().map(|(_, value)| value))
    }

    /// A record of a type, its fields in the order of their names, as a row read from outside is made.
    #[must_use]
    pub fn sorted_as(mut fields: Vec<(Arc<str>, Value)>, ty: Option<(Arc<str>, i64)>) -> Rec {
        fields.sort_by(|a, b| crate::text::order(&a.0, &b.0));
        Rec::new(fields, ty)
    }

    /// A record of a shape, and a value for each of its names, in their order.
    ///
    /// # Panics
    ///
    /// When there are not as many values as names.
    #[must_use]
    pub fn of(shape: Arc<Shape>, values: impl ExactSizeIterator<Item = Value>) -> Rec {
        assert_eq!(shape.names.len(), values.len(), "a value for each name of a record");
        Rec(ThinArc::from_header_and_iter(Head { shape, depth: Depth::default() }, values))
    }

    /// A record with no field and no type.
    #[must_use]
    pub fn empty() -> Rec {
        Rec::new(Vec::new(), None)
    }

    /// What it shares with the records of its names.
    #[must_use]
    pub fn shape(&self) -> &Arc<Shape> {
        &self.0.header.header.shape
    }

    /// How many levels it nests, itself one (`Value::depth_within`).
    pub fn depth_within(&self, left: &mut usize) -> Option<usize> {
        self.0.header.header.depth.within(self.values(), left)
    }

    /// The type and its version, `Order@2`, or none.
    #[must_use]
    pub fn ty(&self) -> &Option<(Arc<str>, i64)> {
        &self.shape().ty
    }

    /// The names of its fields, in order.
    #[must_use]
    pub fn names(&self) -> &[Arc<str>] {
        &self.shape().names
    }

    /// The values of its fields, in order.
    #[must_use]
    pub fn values(&self) -> &[Value] {
        &self.0.slice
    }

    /// How many fields it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.slice.len()
    }

    /// Whether it has no field.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.slice.is_empty()
    }

    /// Its fields, each a name and a value, in order.
    #[must_use = "an iterator does nothing until it is read"]
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (&Arc<str>, &Value)> + ExactSizeIterator + Clone {
        self.names().iter().zip(self.values())
    }

    /// Its fields, each a name and a value of its own, as a record is made again from them.
    #[must_use]
    pub fn fields(&self) -> Vec<(Arc<str>, Value)> {
        self.iter().map(|(name, value)| (name.clone(), value.clone())).collect()
    }

    /// A field, by its name: the first of that name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.shape().position(name).map(|at| &self.0.slice[at])
    }

    /// The same names and type, with these values in their order.
    #[must_use]
    pub fn with_values(&self, values: impl ExactSizeIterator<Item = Value>) -> Rec {
        Rec::of(self.shape().clone(), values)
    }

    /// The same record with the value at a place changed.
    #[must_use]
    pub fn with_value_at(&self, at: usize, value: Value) -> Rec {
        let mut value = Some(value);
        self.with_values(
            self.values()
                .iter()
                .enumerate()
                .map(|(place, held)| if place == at { value.take().unwrap_or_default() } else { held.clone() }),
        )
    }

    /// The same record with the values given at these places, each taken from where it is, and a person's as the value it
    /// is: changed in its own memory when nothing else holds it.
    #[must_use]
    pub fn with_taken(mut self, places: &[usize], given: &mut [Value]) -> Rec {
        let mut take = |values: &mut [Value]| {
            places.iter().zip(&mut *given).for_each(|(at, value)| values[*at] = std::mem::take(value));
            for value in values.iter_mut().filter(|value| matches!(value, Value::Personal(_))) {
                *value = value.reveal().clone();
            }
            true
        };
        if self.change_own(&mut take).is_none() {
            self = self.with_values(self.values().iter().cloned());
            self.change_own(&mut take);
        }
        self
    }

    /// The values of the record given to `change`, to be changed where they are, when nothing else holds the record:
    /// what `change` says of whether one changed. None when something else holds the record too, which is then left
    /// as it is.
    pub fn change_own(&mut self, change: impl FnOnce(&mut [Value]) -> bool) -> Option<bool> {
        self.0.with_arc_mut(|rec| {
            let own = triomphe::Arc::get_mut(rec)?;
            let any = change(own.slice_mut());
            if any {
                own.header_mut().depth = Depth::default();
            }
            Some(any)
        })
    }

    /// The same fields with another type: the record itself when it already has it.
    #[must_use]
    pub fn with_type(&self, ty: &Option<(Arc<str>, i64)>) -> Rec {
        if self.ty() == ty {
            return self.clone();
        }
        let names: Vec<&Arc<str>> = self.names().iter().collect();
        Rec::of(Shape::of(&names, ty.as_ref()), self.values().iter().cloned())
    }

    /// The same record with a field added after the others.
    #[must_use]
    pub fn with_field(&self, name: &Arc<str>, value: Value) -> Rec {
        let mut names: Vec<&Arc<str>> = self.names().iter().collect();
        names.push(name);
        let shape = Shape::of(&names, self.ty().as_ref());
        let mut values = self.values().to_vec();
        values.push(value);
        Rec::of(shape, values.into_iter())
    }

    /// Where the record is in memory, which no other record held at the same time is at.
    #[must_use]
    pub fn addr(&self) -> usize {
        self.0.ptr() as usize
    }

    /// Whether two records are the same in memory, so they are equal without reading them.
    #[must_use]
    pub fn ptr_eq(a: &Rec, b: &Rec) -> bool {
        a.0.ptr() == b.0.ptr()
    }
}

impl Default for Rec {
    fn default() -> Rec {
        Rec::empty()
    }
}

impl PartialEq for Rec {
    fn eq(&self, other: &Rec) -> bool {
        Rec::ptr_eq(self, other) || (*self.shape() == *other.shape() && self.values() == other.values())
    }
}

impl std::fmt::Debug for Rec {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("Rec").field("fields", &self.iter().collect::<Vec<_>>()).field("ty", self.ty()).finish()
    }
}
