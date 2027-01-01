//! A list of values: persistent, so a change makes a new list that shares with the old one all it did not change, and
//! a copy is a count, as the state, a call that runs on it, and a window's copy each keep their own; and indexed by the
//! key each row answers to, its `id` or itself, so a row of a collection is found, changed, or dropped at the cost of
//! the rows on its path, and not of the rows the collection holds. The index is made the second time a list is asked
//! for a row by its key, and carried by each change to the list it makes. A list may also be indexed by what a field of
//! its rows holds, as the rows of an organisation are found by its field, made when first asked and carried as well; a
//! program's own walk of the rows that hold a value in a field has it made the second time (`kept_under`).

use super::Value;
use super::order::{SortKey, sort_key};
use super::tree::{Changer, Cursor, Tree};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError, Weak};

/// The number of the first row of a list made whole, in the middle of the numbers a row may have, so there is room for
/// rows before it and after the last.
const FIRST: u64 = 1 << 47;

/// How far the number of a row put after another, or before it, is from that one's: there is room between the two for
/// rows put there later, so a value put in the middle of a list, or a list joined to another, gives numbers to the
/// rows that are put and leaves every other row its own.
const STEP: u64 = 1 << 12;

/// One more than the last number a row may have: the rows of the parts of a joined list are numbered apart above it.
const END: u64 = 1 << PART_BITS;

// When the rows around the place where two lists meet are numbered again to make room, they are left this far apart
// at least, so the next values put there find room without numbering them once more.
const SPREAD: u64 = 64;

// Numbers from one on, each so far after the one before.
fn numbers(first: u64, step: u64) -> impl Iterator<Item = u64> {
    (0..).map(move |at| first + at * step)
}

/// Below this many rows a list is read row by row rather than through an index, which costs more to make.
const SMALL: usize = 32;

// A list is followed row by row from an earlier one while no more than one row in so many, and a few, are not the
// same ones: past that, reading both whole costs no more than what changed.
const APART: usize = 4;

// The indexes of a list go on to a list made from it by the rows that changed while those are no more than one row in
// so many, and a few: past that, making them again when they are asked for costs less.
const CARRIED: usize = 16;

/// What a row answers to, as the index keeps it: a hash of an `Id`, a number, a time, a text, an amount, a truth, or a tag,
/// each of a kind of its own, so the text `"7"` and the number 7 are two keys. Two keys may share a hash, so a hash only
/// says where to look: each row the index has under it is read back and compared with the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RowKey(u64);

// FNV-1a over the bytes of a key, after a byte for its kind: the same on every machine.
fn hashed(kind: u8, bytes: &[u8]) -> u64 {
    let step = |hash: u64, byte: u8| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
    bytes.iter().fold(step(0xcbf2_9ce4_8422_2325, kind), |hash, byte| step(hash, *byte))
}

impl RowKey {
    /// The key a value is, when it is one.
    #[must_use]
    pub fn of(value: &Value) -> Option<RowKey> {
        Some(RowKey(match value {
            Value::Id(bytes) => hashed(0, bytes),
            Value::Int(n) => hashed(1, &n.to_le_bytes()),
            Value::Text(text) => hashed(2, text.as_bytes()),
            Value::Fixed(n) => hashed(6, n.bytes()),
            Value::Decimal(n) => {
                let (units, scale) = n.parts();
                let mut bytes = [0u8; 17];
                bytes[..16].copy_from_slice(&units.to_le_bytes());
                bytes[16] = scale;
                hashed(7, &bytes)
            }
            Value::Float(n) => hashed(8, &n.get().to_le_bytes()),
            Value::Money { amount, currency } => {
                let mut bytes = [0u8; 11];
                bytes[..8].copy_from_slice(&amount.to_le_bytes());
                bytes[8..].copy_from_slice(currency.as_str().as_bytes());
                hashed(3, &bytes)
            }
            Value::Time(at) => hashed(9, &at.to_le_bytes()),
            Value::Duration(ms) => hashed(10, &ms.to_le_bytes()),
            Value::Date(day) => hashed(11, &day.days().to_le_bytes()),
            Value::Bytes(bytes) => hashed(12, bytes),
            Value::TimeOfDay(time) => hashed(15, &time.ms().to_le_bytes()),
            Value::Zone(zone) => hashed(16, zone.name().as_bytes()),
            Value::Bool(b) => hashed(4, &[u8::from(*b)]),
            Value::Tag(name) => hashed(5, name.as_bytes()),
            Value::Some(held) => hashed(13, &RowKey::of(held.reveal())?.0.to_le_bytes()),
            _ => return None,
        }))
    }

    /// The key of what a field of a row holds: that of a value, and one of its own for an `Option` that is empty.
    #[must_use]
    pub fn of_field(value: &Value) -> Option<RowKey> {
        match value.reveal() {
            Value::None => Some(RowKey(hashed(14, &[]))),
            held => RowKey::of(held),
        }
    }

    /// The key a row answers to: its `id`, or itself.
    #[must_use]
    pub fn of_row(row: &Value) -> Option<RowKey> {
        match row {
            Value::Rec(_) => RowKey::of(row.field("id")?.reveal()),
            other => RowKey::of(other),
        }
    }
}

/// Whether a row answers to a key: it is the key, as in a list of identities, or carries it as its `id`.
#[must_use]
pub fn same_row(row: &Value, key: &Value) -> bool {
    row == key || row.field("id").map_or(&Value::None, Value::reveal) == key
}

/// A row of a list, by the number it keeps while it is there: its place among the rows is the place of its number, so
/// slots of one list are ordered as their rows are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot(u64);

// Every row by its key and its number, so the rows of one key are one after another in their order.
type Index = Tree<(RowKey, u64), ()>;

// The rows by what a field of theirs holds, each key's rows by their number: a row whose field is not one key, or that
// has no such field, is under none, and is one a reader tests itself.
type ByField = Tree<Option<RowKey>, Under>;

/// The rows under one key of a field, by their number, the rows themselves and not where they are: so the rows of an
/// organisation or of a domain are a list of their own at the cost of finding their key, and walked as fast as any
/// list. `mixed` when two of them do not hold the same in the field, as values that share a hash, or a value and the
/// same as a person's: a reader then tests each.
#[derive(Clone, Debug)]
struct Under {
    rows: Tree<u64, Value>,
    mixed: bool,
}

impl Under {
    // The rows with a row put in under its number, and whether they still hold the same in the field.
    fn with(&self, field: &str, number: u64, row: &Value) -> Under {
        let rows = self.rows.insert(number, row.clone());
        // Another row of the key, which every row of it held the same as when it was not mixed.
        let other = rows.iter().take(2).find(|(held, _)| **held != number).map(|(_, other)| other);
        let mixed = (self.mixed || other.is_some_and(|other| other.field(field) != row.field(field))) && rows.len() > 1;
        Under { rows, mixed }
    }
}

/// The index of a field, with the mark of the last change to the rows under each key: a number no other change was
/// given, so two lists whose rows under a key bear the same mark hold the same rows there.
#[derive(Clone, Debug)]
struct FieldIndex {
    by: ByField,
    marks: Tree<Option<RowKey>, u64>,
    /// The mark of the index's making, which every key it was not changed under since bears.
    made: u64,
}

// The indexes of the fields a list was asked by, each with its field.
type Fields = Vec<(Arc<str>, FieldIndex)>;

/// A row's place in an order: the key of its field, which way the order goes, and its number, so rows of one key keep
/// the list's order whichever way the order goes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Ranked {
    key: SortKey,
    desc: bool,
}

impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Ranked) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Ranked {
    fn cmp(&self, other: &Ranked) -> std::cmp::Ordering {
        if self.desc { other.key.cmp(&self.key) } else { self.key.cmp(&other.key) }
    }
}

/// The rows in the order of a field, as a flow sorts them: its field, the tags of its kind, which way it goes, and the
/// rows by their place in it.
#[derive(Clone, Debug)]
struct OrderIndex {
    field: Arc<str>,
    tags: Arc<[String]>,
    desc: bool,
    by: Tree<(Ranked, u64), ()>,
}

impl OrderIndex {
    fn ranked(&self, row: &Value) -> Ranked {
        Ranked { key: sort_key(row.field(&self.field), &self.tags), desc: self.desc }
    }
}

// The marks given so far: each index made and each change it carries takes the next.
static MARKS: AtomicU64 = AtomicU64::new(1);

fn next_mark() -> u64 {
    MARKS.fetch_add(1, Ordering::Relaxed)
}

/// What the rows of a list under a key of a field are at: the same while no row comes there, leaves, or is written,
/// and the rows with no key there, which a reader tests itself, too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stamp {
    keyed: u64,
    loose: u64,
}

/// Which list a list is, without holding its rows: equal for the same list, unchanged, and for no other.
#[derive(Clone, Debug)]
pub struct Mark(Weak<Inner>);

impl PartialEq for Mark {
    fn eq(&self, other: &Mark) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for Mark {}

#[derive(Debug)]
struct Inner {
    rows: Tree<u64, Value>,
    index: OnceLock<Index>,
    asked: AtomicBool,
    // The fields a walk asked the list by, or a list this one was made from, each a bit by its name (`kept_under`).
    walked: AtomicU64,
    fields: OnceLock<Mutex<Fields>>,
    orders: OnceLock<Mutex<Vec<OrderIndex>>>,
}

impl Inner {
    // Whether an index of a field or of an order was made of the list, which a change of its rows is to keep right.
    fn indexed_beside(&self) -> bool {
        let made = |lock: Option<bool>| lock.unwrap_or(false);
        made(self.fields.get().map(|by| !by.lock().unwrap_or_else(PoisonError::into_inner).is_empty()))
            || made(self.orders.get().map(|by| !by.lock().unwrap_or_else(PoisonError::into_inner).is_empty()))
    }

    // Whether no index was made of the list: of its keys, of a field, or of an order.
    fn plain(&self) -> bool {
        self.index.get().is_none() && self.fields.get().is_none() && self.orders.get().is_none()
    }
}

// What a field of a row holds, as a key.
fn field_key(row: &Value, field: &str) -> Option<RowKey> {
    match row {
        Value::Rec(_) => RowKey::of_field(row.field(field)?),
        _ => None,
    }
}

// An index of the keys of a list after a change: a row's key taken away, and one put in.
fn carried_keys(index: &Index, number: u64, gone: Option<&Value>, came: Option<&Value>) -> Index {
    moved_key(index, number, gone.and_then(RowKey::of_row), came.and_then(RowKey::of_row))
}

// The indexes of the orders a list was asked in after the row of a number changed: its place taken away, and one put
// in. A row ranked where it was, as most that change are, leaves an order as it is.
fn carry_orders(orders: &mut [OrderIndex], number: u64, gone: Option<&Value>, came: Option<&Value>) {
    for order in orders {
        let (was, now) = (gone.map(|row| order.ranked(row)), came.map(|row| order.ranked(row)));
        if was.is_some() && was == now {
            continue;
        }
        if let Some(was) = was {
            order.by = order.by.remove(&(was, number));
        }
        if let Some(now) = now {
            order.by = order.by.insert((now, number), ());
        }
    }
}

// The indexes of the fields a list was asked by after the row of a number changed: its key taken away, and one put in.
fn carry_fields(fields: &mut Fields, number: u64, gone: Option<&Value>, came: Option<&Value>) {
    for (field, index) in fields {
        let (was, now) = (gone.map(|row| field_key(row, field)), came.map(|row| field_key(row, field)));
        // The rows under the key the row left and the key it came to are no longer what they were.
        let change = next_mark();
        for key in was.iter().chain(now.iter()) {
            index.marks = index.marks.insert(*key, change);
        }
        // A row whose field holds what it held stays under its key, the row written in its place.
        if let Some(was) = was
            && now != Some(was)
            && let Some(under) = index.by.get(&was)
        {
            let rows = under.rows.remove(&number);
            index.by = if rows.is_empty() {
                index.by.remove(&was)
            } else {
                index.by.insert(was, Under { mixed: under.mixed && rows.len() > 1, rows })
            };
        }
        if let (Some(now), Some(row)) = (now, came) {
            let under = match index.by.get(&now) {
                Some(under) => under.with(field, number, row),
                None => Under { rows: Tree::new().insert(number, row.clone()), mixed: false },
            };
            index.by = index.by.insert(now, under);
        }
    }
}

// What changes the rows of a list by a rule (`List::change`), and what its indexes are carried by after: when the
// list has its index of keys, the rows found by another key once changed, the number of each with the key it had and
// the one it has; and when it has an index of a field or of an order, each row that changed, as it was and as it is.
struct Rows<'a, R> {
    rule: &'a R,
    keyed: bool,
    moved: Vec<(u64, Option<RowKey>, Option<RowKey>)>,
    beside: bool,
    changed: Vec<(u64, Value, Value)>,
}

impl<R: Fn(&Value) -> Option<Value>> Rows<'_, R> {
    // Whether the rule changes what a row's key is read from (`RowKey::of_row`): the row itself, or the `id` of a
    // record. The keys of a row are worked out when this says so, and of one changed where it is the key it had is
    // read before it changes.
    fn rekeys(&self, row: &Value) -> bool {
        match row {
            Value::Rec(_) => {
                (self.rule)(row).is_some() || row.field("id").is_some_and(|id| id.made_all(self.rule).is_some())
            }
            other => other.made_all(self.rule).is_some(),
        }
    }

    fn keys(&mut self, number: u64, before: Option<RowKey>, after: Option<RowKey>) {
        if before != after {
            self.moved.push((number, before, after));
        }
    }
}

impl<R: Fn(&Value) -> Option<Value>> Changer<u64, Value> for Rows<'_, R> {
    fn own(&mut self, number: &u64, row: &mut Value) -> bool {
        // What the row was is kept for the indexes beside, so another is made of it, in its place.
        if self.beside {
            let next = self.made(number, row);
            return next.map(|next| *row = next).is_some();
        }
        let before = (self.keyed && self.rekeys(row)).then(|| RowKey::of_row(row));
        let any = row.change_all(self.rule);
        if let Some(before) = before {
            self.keys(*number, before, RowKey::of_row(row));
        }
        any
    }

    fn made(&mut self, number: &u64, row: &Value) -> Option<Value> {
        let next = row.made_all(self.rule)?;
        if self.keyed && self.rekeys(row) {
            self.keys(*number, RowKey::of_row(row), RowKey::of_row(&next));
        }
        if self.beside {
            self.changed.push((*number, row.clone(), next.clone()));
        }
        Some(next)
    }
}

// An index of the keys of a list after the row of a number went from one key to another.
fn moved_key(index: &Index, number: u64, gone: Option<RowKey>, came: Option<RowKey>) -> Index {
    // A row written again under the key it had, as most writes are, leaves the index as it was.
    if gone.is_some() && gone == came {
        return index.clone();
    }
    let left = gone.map_or_else(|| index.clone(), |key| index.remove(&(key, number)));
    came.map_or_else(|| left.clone(), |key| left.insert((key, number), ()))
}

/// A list of values.
#[derive(Clone, Debug)]
pub struct List(Arc<Inner>);

/// A row that differs between two versions of a list: its slot, and what it was and is, none where it was not there.
pub type Changed = (Slot, Option<Value>, Option<Value>);

/// Rows of a list, in the slots they have there, among which is every one whose field holds a key.
#[derive(Clone, Debug)]
pub struct Found {
    /// The rows.
    pub rows: List,
    /// Whether the field of each holds the same as that of the others: then it holds what was asked for in all, or in
    /// none, whose key shares its hash.
    pub alike: bool,
}

static EMPTY: LazyLock<List> = LazyLock::new(List::new);

impl Default for List {
    fn default() -> Self {
        List::new()
    }
}

impl List {
    /// An empty list.
    #[must_use]
    pub fn new() -> List {
        List::of(Tree::new(), None)
    }

    /// The empty list, shared.
    #[must_use]
    pub fn empty() -> &'static List {
        &EMPTY
    }

    fn of(rows: Tree<u64, Value>, index: Option<Index>) -> List {
        List::with_indexes(rows, index, None, None)
    }

    fn with_indexes(
        rows: Tree<u64, Value>,
        index: Option<Index>,
        fields: Option<Fields>,
        orders: Option<Vec<OrderIndex>>,
    ) -> List {
        let lock = OnceLock::new();
        if let Some(index) = index {
            let _ = lock.set(index);
        }
        let by = OnceLock::new();
        if let Some(fields) = fields {
            let _ = by.set(Mutex::new(fields));
        }
        let ordered = OnceLock::new();
        if let Some(orders) = orders {
            let _ = ordered.set(Mutex::new(orders));
        }
        let (asked, walked) = (AtomicBool::new(false), AtomicU64::new(0));
        List(Arc::new(Inner { rows, index: lock, asked, walked, fields: by, orders: ordered }))
    }

    /// The rows at the places `from` to `from + count` in the order a flow sorts them by a field, as `sort_key` orders
    /// its values, `desc` the other way, rows of one value in the list's order either way: through an index of the
    /// order, made the first time the list is asked and carried by each change, so a page of the order costs the rows
    /// on its path.
    #[must_use]
    pub fn in_order(&self, field: &str, tags: &[String], desc: bool, from: usize, count: usize) -> Vec<Slot> {
        let orders = self.0.orders.get_or_init(|| Mutex::new(Vec::new()));
        let mut orders = orders.lock().unwrap_or_else(PoisonError::into_inner);
        let found =
            orders.iter().position(|order| *order.field == *field && *order.tags == *tags && order.desc == desc);
        let at = if let Some(at) = found {
            at
        } else {
            let mut order = OrderIndex { field: field.into(), tags: tags.into(), desc, by: Tree::new() };
            let mut ranked: Vec<((Ranked, u64), ())> =
                self.0.rows.iter().map(|(number, row)| ((order.ranked(row), *number), ())).collect();
            ranked.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            order.by = Tree::from_sorted(ranked);
            orders.push(order);
            orders.len() - 1
        };
        let by = &orders[at].by;
        (from..from.saturating_add(count).min(by.len()))
            .filter_map(|place| by.nth(place).map(|((_, number), ())| Slot(*number)))
            .collect()
    }

    // The indexes of orders after a change, when this list has any (`carry_orders`).
    fn carried_orders(&self, number: u64, gone: Option<&Value>, came: Option<&Value>) -> Option<Vec<OrderIndex>> {
        let mut orders = self.0.orders.get()?.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if orders.is_empty() {
            return None;
        }
        carry_orders(&mut orders, number, gone, came);
        Some(orders)
    }

    /// The rows whose field holds a key, with those whose field is not one key and any whose field shares its hash, which
    /// a reader tests itself: of a long list through an index of the field, made the first time it is asked and carried by
    /// each change, so they are shared and not copied; and every row of a short one, or when it is not one key.
    #[must_use]
    pub fn found(&self, field: &str, key: &Value) -> Found {
        let Some(wanted) = RowKey::of_field(key).filter(|_| self.len() >= SMALL) else {
            return Found { rows: self.clone(), alike: false };
        };
        let by = self.field_index(field);
        match (by.get(&Some(wanted)), by.get(&None)) {
            (Some(hit), None) => Found { rows: List::of(hit.rows.clone(), None), alike: !hit.mixed },
            (None, Some(loose)) => Found { rows: List::of(loose.rows.clone(), None), alike: false },
            (None, None) => Found { rows: List::new(), alike: true },
            // The two in the order of the rows, as their numbers are.
            (Some(hit), Some(loose)) => {
                let mut both: Vec<(u64, Value)> =
                    hit.rows.iter().chain(loose.rows.iter()).map(|(number, row)| (*number, row.clone())).collect();
                both.sort_by_key(|(number, _)| *number);
                Found { rows: List::of(Tree::from_sorted(both), None), alike: false }
            }
        }
    }

    /// The rows a walk that tests each goes over in place of every row, when it keeps only those whose field holds a key:
    /// what `found` finds. None of a short list and of what is no key, and none the first time a list is asked so by a
    /// field no index was made of, which it notes: the next time, the index is made, of this list or of one made from it
    /// by a change. So a collection, which is walked turn after turn, is read through the index, and a list a program
    /// makes on its way and reads once is read as it is, with no index made of it for that.
    #[must_use]
    pub fn kept_under(&self, field: &str, key: &Value) -> Option<List> {
        RowKey::of_field(key).filter(|_| self.len() >= SMALL)?;
        // Two fields may share a bit, and the index of one is then made the first time: nothing is found wrong by it.
        let bit = 1 << (hashed(0, field.as_bytes()) % 64);
        let first = self.0.walked.fetch_or(bit, Ordering::Relaxed) & bit == 0;
        if first && !self.indexed_by(field) {
            return None;
        }
        Some(self.found(field, key).rows)
    }

    // Whether an index of a field was made.
    fn indexed_by(&self, field: &str) -> bool {
        self.0.fields.get().is_some_and(|fields| {
            fields.lock().unwrap_or_else(PoisonError::into_inner).iter().any(|(name, _)| **name == *field)
        })
    }

    // What walks asked this list by is known of a list made from it.
    fn walked_as(self, earlier: &List) -> List {
        self.0.walked.fetch_or(earlier.0.walked.load(Ordering::Relaxed), Ordering::Relaxed);
        self
    }

    /// How many rows `found` finds.
    #[must_use]
    pub fn many(&self, field: &str, key: &Value) -> usize {
        let Some(wanted) = RowKey::of_field(key).filter(|_| self.len() >= SMALL) else { return self.len() };
        let by = self.field_index(field);
        [Some(wanted), None].iter().filter_map(|key| by.get(key)).map(|under| under.rows.len()).sum()
    }

    // The index of a field, made the first time the list is asked by it.
    fn field_index(&self, field: &str) -> ByField {
        let fields = self.0.fields.get_or_init(|| Mutex::new(Vec::new()));
        let mut fields = fields.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, index)) = fields.iter().find(|(name, _)| **name == *field) {
            return index.by.clone();
        }
        let mut keys: Vec<(Option<RowKey>, u64, &Value)> =
            self.0.rows.iter().map(|(number, row)| (field_key(row, field), *number, row)).collect();
        // By key, and the rows of one key by their number, as the rows are.
        keys.sort_by_key(|entry| entry.0);
        let mut unders: Vec<(Option<RowKey>, Under)> = Vec::new();
        for run in keys.chunk_by(|a, b| a.0 == b.0) {
            let first = run[0].2.field(field);
            let mixed = run.iter().any(|(_, _, row)| row.field(field) != first);
            let rows = Tree::from_sorted(run.iter().map(|(_, number, row)| (*number, (*row).clone())));
            unders.push((run[0].0, Under { rows, mixed }));
        }
        // Every key bears the mark of the index's making, which no other list's index shares.
        let index = FieldIndex { by: Tree::from_sorted(unders), marks: Tree::new(), made: next_mark() };
        let by = index.by.clone();
        fields.push((field.into(), index));
        by
    }

    /// The rows whose field holds a value, in their order and in the slots they have here, as a list of their own: of a
    /// long list, the rows its index of the field keeps under the value, shared and not copied, so the rows of an
    /// organisation or of a domain cost the finding of their key and not the rows there are; of a short one, each row
    /// tested.
    #[must_use]
    pub fn holding(&self, field: &str, value: &Value) -> List {
        let holds = |row: &Value| row.field(field).unwrap_or(&Value::None) == value;
        let tested = |rows: &Tree<u64, Value>| {
            let held = rows.iter().filter(|(_, row)| holds(row)).map(|(number, row)| (*number, row.clone()));
            List::of(Tree::from_sorted(held), None)
        };
        let Some(wanted) = RowKey::of(value).filter(|_| self.len() >= SMALL) else { return tested(&self.0.rows) };
        let by = self.field_index(field);
        let Some(under) = by.get(&Some(wanted)) else { return List::new() };
        if under.mixed {
            return tested(&under.rows);
        }
        // Every row here holds what the first holds. An index of every row says where each of these is: a row it has under
        // a key is read back, and one that is not here is none.
        match under.rows.nth(0) {
            Some((_, first)) if holds(first) => List::of(under.rows.clone(), self.0.index.get().cloned()),
            _ => List::new(),
        }
    }

    /// The rows that are not what they were in an earlier version of this list, by their slots, each as it was and as it
    /// is, at the cost of what changed and not of the rows there are: none when there are more than `most`.
    #[must_use]
    pub fn changes_from(&self, earlier: &List, most: usize) -> Option<Vec<Changed>> {
        let changed = self.0.rows.changes_from(&earlier.0.rows, most, |a, b| a == b)?;
        Some(changed.into_iter().map(|(number, was, now)| (Slot(number), was, now)).collect())
    }

    /// The slots whose rows are not the same ones as in an earlier version of this list, or are in one of the two alone,
    /// found through what the two do not share and without reading a row, so they cost the rows a write touched and not
    /// the rows there are: none when they are more than a part of the list, which is then not followed row by row. A row
    /// that is not the same one may still be equal to the one before, as `Value::same` says.
    #[must_use]
    pub fn apart_from(&self, earlier: &List) -> Option<Vec<Slot>> {
        let most = self.len().max(earlier.len()) / APART + SMALL;
        let mut slots = Vec::new();
        let whole = self.0.rows.differs_from(&earlier.0.rows, Value::same, |number, _, _| {
            let room = slots.len() < most;
            if room {
                slots.push(Slot(*number));
            }
            room
        });
        whole.then_some(slots)
    }

    /// The rows written again where they were since an earlier version of this list, each with its slot, when that is
    /// all that was done to it: none when a row came or went, which the first slot that is in one of the two alone
    /// says, or when the rows are more than a part of the list. Found as `apart_from` finds its slots, so a list that
    /// is not one of these costs the way to that slot, and one that is, the rows written.
    #[must_use]
    pub fn rewritten_from<'a>(&'a self, earlier: &'a List) -> Option<Vec<(Slot, &'a Value)>> {
        let most = self.len() / APART + SMALL;
        let mut rows = Vec::new();
        let whole = self.0.rows.differs_from(&earlier.0.rows, Value::same, |number, was, now| match (was, now) {
            (Some(_), Some(row)) if rows.len() < most => {
                rows.push((Slot(*number), row));
                true
            }
            _ => false,
        });
        whole.then_some(rows)
    }

    /// This list as one made from an earlier version of it, when the slots given are those of the rows that are not
    /// the same ones in both: the list itself when it has each index the earlier one has, and else the earlier one with
    /// those rows put in, replaced, or taken away, which carries them. A program makes a list from another in ways that
    /// carry no index, a part of it joined to another part, or made before the index was; the list a write leaves is
    /// then still found in, and read in each order, at the cost of the rows written, as one written by a key is. The
    /// list itself too when the rows are so many that the indexes cost less to make again.
    #[must_use]
    pub fn following(self, earlier: &List, slots: &[Slot]) -> List {
        let (now, was) = (&self.0, &earlier.0);
        let behind = (was.index.get().is_some() && now.index.get().is_none())
            || (was.fields.get().is_some() && now.fields.get().is_none())
            || (was.orders.get().is_some() && now.orders.get().is_none());
        if !behind || slots.len() > earlier.len() / CARRIED + SMALL {
            return self.walked_as(earlier);
        }
        let row = |list: &List, slot: &Slot| list.0.rows.get(&slot.0).cloned();
        slots.iter().fold(earlier.clone(), |list, slot| {
            let was = row(&list, slot);
            list.with_row(slot.0, was.as_ref(), row(&self, slot))
        })
    }

    /// The first rows, at most `most`, whose field holds a value, in their order: of a long list through its index of
    /// the field, so they cost the rows found and not the rows there are.
    #[must_use]
    pub fn slots_holding(&self, field: &str, value: &Value, most: usize) -> Vec<Slot> {
        let holds = |row: &Value| row.field(field).unwrap_or(&Value::None) == value;
        let Some(wanted) = RowKey::of(value).filter(|_| self.len() >= SMALL) else {
            return self.0.rows.iter().filter(|(_, row)| holds(row)).take(most).map(|(at, _)| Slot(*at)).collect();
        };
        let by = self.field_index(field);
        let Some(under) = by.get(&Some(wanted)) else { return Vec::new() };
        under.rows.iter().filter(|(_, row)| holds(row)).take(most).map(|(at, _)| Slot(*at)).collect()
    }

    /// What the rows whose field holds a key are at, with the rows whose field is not one key: none until the list was
    /// asked for them by `found`, which makes the index the stamp is read from.
    #[must_use]
    pub fn stamp(&self, field: &str, key: &Value) -> Option<Stamp> {
        let wanted = RowKey::of_field(key)?;
        let fields = self.0.fields.get()?.lock().unwrap_or_else(PoisonError::into_inner);
        let (_, index) = fields.iter().find(|(name, _)| **name == *field)?;
        let mark = |key: Option<RowKey>| index.marks.get(&key).copied().unwrap_or(index.made);
        Some(Stamp { keyed: mark(Some(wanted)), loose: mark(None) })
    }

    // The indexes of fields after a change, when this list has any (`carry_fields`).
    fn carried_fields(&self, number: u64, gone: Option<&Value>, came: Option<&Value>) -> Option<Fields> {
        let mut fields = self.0.fields.get()?.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if fields.is_empty() {
            return None;
        }
        carry_fields(&mut fields, number, gone, came);
        Some(fields)
    }

    /// How many values it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.rows.len()
    }

    /// Whether it holds none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.rows.is_empty()
    }

    /// The value at a place.
    #[must_use]
    pub fn get(&self, at: usize) -> Option<&Value> {
        self.0.rows.nth(at).map(|(_, value)| value)
    }

    /// The first value.
    #[must_use]
    pub fn first(&self) -> Option<&Value> {
        self.get(0)
    }

    /// The last value.
    #[must_use]
    pub fn last(&self) -> Option<&Value> {
        self.0.rows.last().map(|(_, value)| value)
    }

    /// The values, in order.
    #[must_use]
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &Value> {
        self.0.rows.iter().map(|(_, value)| value)
    }

    /// The rows with the slot each is in, in their order.
    #[must_use]
    pub fn rows(&self) -> impl ExactSizeIterator<Item = (Slot, &Value)> {
        self.0.rows.iter().map(|(number, row)| (Slot(*number), row))
    }

    /// The values in order, a run of them at a time, each a slice: a loop over every row runs as fast as over one.
    pub fn runs(&self) -> impl Iterator<Item = &[Value]> {
        self.0.rows.leaves()
    }

    /// A walk of the values, in order, which holds the list it walks.
    #[must_use]
    pub fn cursor(&self) -> Cursor<u64, Value> {
        self.0.rows.cursor()
    }

    /// The values, in order, as a vector of their own.
    #[must_use]
    pub fn to_vec(&self) -> Vec<Value> {
        self.iter().cloned().collect()
    }

    /// Which list this is, which no list made after it is taken for, though this one be gone.
    #[must_use]
    pub fn mark(&self) -> Mark {
        Mark(Arc::downgrade(&self.0))
    }

    /// Whether two lists are the same rows, which makes them equal without reading them.
    #[must_use]
    pub fn same(&self, other: &List) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.rows.same(&other.0.rows)
    }

    // The index, when it is made or worth making: a list asked a second time for a row by its key, or one a write asks,
    // whose next list takes the index on, so it is worth making at once.
    fn index(&self, write: bool) -> Option<&Index> {
        if let Some(index) = self.0.index.get() {
            return Some(index);
        }
        if self.len() < SMALL || !(self.0.asked.swap(true, Ordering::Relaxed) || write) {
            return None;
        }
        Some(self.0.index.get_or_init(|| {
            let keyed = |(number, row): (&u64, &Value)| Some((RowKey::of_row(row)?, *number));
            let mut keys: Vec<(RowKey, u64)> = self.0.rows.iter().filter_map(keyed).collect();
            keys.sort_unstable();
            Tree::from_sorted(keys.into_iter().map(|key| (key, ())))
        }))
    }

    // The numbers of the rows an index has under a key, in their order, given to `each` while it says to go on: the
    // index is gone down once for them all. A row under a key may answer to another that is kept as it is.
    fn under(index: &Index, wanted: RowKey, mut each: impl FnMut(u64) -> bool) {
        index.each_from(&(wanted, 0), |(held, number), ()| *held == wanted && each(*number));
    }

    // Whether the row of a number answers to a key.
    fn answers(&self, number: u64, key: &Value) -> bool {
        self.0.rows.get(&number).is_some_and(|row| same_row(row, key))
    }

    /// The first row that answers to a key.
    #[must_use]
    pub fn find(&self, key: &Value) -> Option<Slot> {
        self.find_by(key, false).0
    }

    /// The first row that answers to a key, and how many rows were read to find it: those before it of a list with no
    /// index yet, every one when the index is made, and none when it says where the row is.
    #[must_use]
    pub fn look_for(&self, key: &Value) -> (Option<Slot>, usize) {
        self.find_by(key, false)
    }

    /// The first row that answers to a key, as a write asks it: the list it makes takes the index on, so a list that
    /// is written is indexed at once, and every list written after it is too.
    #[must_use]
    pub fn find_to_write(&self, key: &Value) -> Option<Slot> {
        self.find_by(key, true).0
    }

    fn find_by(&self, key: &Value, write: bool) -> (Option<Slot>, usize) {
        let made = self.0.index.get().is_some();
        if let Some(wanted) = RowKey::of(key)
            && let Some(index) = self.index(write)
        {
            let mut first = None;
            Self::under(index, wanted, |number| {
                first = self.answers(number, key).then_some(Slot(number));
                first.is_none()
            });
            return (first, if made { 0 } else { self.len() });
        }
        let at = self.0.rows.iter().position(|(_, row)| same_row(row, key));
        (at.and_then(|at| self.slot_at(at)), at.map_or(self.len(), |at| at + 1))
    }

    /// Every row that answers to one of these keys, with the place among them of the key it answers to, the rows in
    /// their order. The index of the list is gone through in the order of its keys, and the rows it names are then
    /// read in theirs: many keys are found without going from one end of the list to the other for each. A key the
    /// index holds no rows by, and the keys of a list with no index, are found by reading every row once.
    #[must_use]
    pub fn find_each(&self, keys: &[Value]) -> Vec<(Slot, usize)> {
        let (mut wanted, mut read): (Vec<(RowKey, usize)>, Vec<usize>) = (Vec::new(), Vec::new());
        let keyed = self.index(true).is_some();
        for (at, key) in keys.iter().enumerate() {
            match RowKey::of(key).filter(|_| keyed) {
                Some(key) => wanted.push((key, at)),
                None => read.push(at),
            }
        }
        let mut found: Vec<(Slot, usize)> = Vec::with_capacity(wanted.len());
        if let Some(index) = self.0.index.get().filter(|_| !wanted.is_empty()) {
            wanted.sort_unstable();
            let mut under: Vec<(u64, usize)> = Vec::with_capacity(wanted.len());
            for (key, at) in wanted {
                Self::under(index, key, |number| {
                    under.push((number, at));
                    true
                });
            }
            under.sort_unstable();
            found.extend(
                under.into_iter().filter(|(number, at)| self.answers(*number, &keys[*at])).map(|(n, at)| (Slot(n), at)),
            );
        }
        if !read.is_empty() {
            let indexed = !found.is_empty();
            for (number, row) in &self.0.rows {
                found.extend(read.iter().filter(|at| same_row(row, &keys[**at])).map(|at| (Slot(*number), *at)));
            }
            if indexed {
                found.sort_unstable();
            }
        }
        found
    }

    /// The row in a slot.
    #[must_use]
    pub fn row(&self, slot: Slot) -> Option<&Value> {
        self.0.rows.get(&slot.0)
    }

    /// The place of a slot among the rows.
    #[must_use]
    pub fn place(&self, slot: Slot) -> usize {
        self.0.rows.rank(&slot.0)
    }

    /// The slot of the row at a place.
    #[must_use]
    pub fn slot_at(&self, at: usize) -> Option<Slot> {
        self.0.rows.nth(at).map(|(number, _)| Slot(*number))
    }

    // The index after a change, when this list has one.
    fn carried(&self, number: u64, gone: Option<&Value>, came: Option<&Value>) -> Option<Index> {
        Some(carried_keys(self.0.index.get()?, number, gone, came))
    }

    // The number of a row put after the last: none when the numbers above it are used up, as they are for a list
    // given a row each millisecond for a year, which is then numbered again.
    fn after_last(&self) -> Option<u64> {
        self.0.rows.last().map_or(Some(FIRST), |(number, _)| Some(number + STEP).filter(|next| *next < END))
    }

    /// The list with a value after its last.
    #[must_use]
    pub fn push(&self, value: Value) -> List {
        match self.after_last() {
            Some(number) => self.with_row(number, None, Some(value)),
            None => self.iter().cloned().chain([value]).collect(),
        }
    }

    /// This list with a value after its last, as `push` makes one: one nothing else holds, and that no index of a field
    /// or of an order was made of, is changed where it is with its index, so a list built one value after another copies
    /// nothing.
    #[must_use]
    pub fn pushed(mut self, value: Value) -> List {
        let number = self.after_last();
        let plain =
            Arc::get_mut(&mut self.0).filter(|inner| inner.fields.get().is_none() && inner.orders.get().is_none());
        let (Some(inner), Some(number)) = (plain, number) else { return self.push(value) };
        if let Some(index) = inner.index.get_mut()
            && let Some(key) = RowKey::of_row(&value)
        {
            index.put((key, number), ());
        }
        inner.rows.put(number, value);
        self
    }

    // The list with the row of a number put in, replaced, or taken away, from what it was.
    fn with_row(&self, number: u64, was: Option<&Value>, now: Option<Value>) -> List {
        let index = self.carried(number, was, now.as_ref());
        let fields = self.carried_fields(number, was, now.as_ref());
        let orders = self.carried_orders(number, was, now.as_ref());
        let rows = match now {
            Some(now) => self.0.rows.insert(number, now),
            None => self.0.rows.remove(&number),
        };
        List::with_indexes(rows, index, fields, orders).walked_as(self)
    }

    /// The list with the row in a slot replaced, in its place.
    #[must_use]
    pub fn set(&self, slot: Slot, value: Value) -> List {
        self.with_row(slot.0, self.row(slot), Some(value))
    }

    /// The list without the row in a slot.
    #[must_use]
    pub fn remove(&self, slot: Slot) -> List {
        self.with_row(slot.0, self.row(slot), None)
    }

    /// This list with the rows in some slots replaced, each in its place as `set` replaces one, a slot given twice
    /// holding the value given last. The indexes are carried to the list made: a list of the state is found in, and
    /// read in each order, as before. Where no index of a field or of an order was made of the list, a list nothing
    /// else holds is changed where it is, and of one that is shared the rows are put in a copy of its own that shares
    /// with it what holds none of them, so a node of the list is made again once however many of its rows change, as
    /// when what a log holds of people is sealed or opened; with one of those indexes each row costs its path, as it
    /// does replaced alone. Rows changed by a rule where they are, as when a person is forgotten, go through `change`,
    /// which carries those indexes too.
    #[must_use]
    pub fn set_each(self, changed: Vec<(Slot, Value)>) -> List {
        if self.0.indexed_beside() {
            return changed.into_iter().fold(self, |list, (slot, value)| list.set(slot, value));
        }
        let (mut rows, mut index, walked) = match Arc::try_unwrap(self.0) {
            Ok(own) => (own.rows, own.index.into_inner(), own.walked.into_inner()),
            Err(shared) => (shared.rows.clone(), shared.index.get().cloned(), shared.walked.load(Ordering::Relaxed)),
        };
        for (slot, value) in changed {
            if let Some(index) = &mut index {
                *index = carried_keys(index, slot.0, rows.get(&slot.0), Some(&value));
            }
            rows.put(slot.0, value);
        }
        let list = List::with_indexes(rows, index, None, None);
        list.0.walked.store(walked, Ordering::Relaxed);
        list
    }
    /// The rows in these slots changed by a rule, or every row when no slots are given: each row `rule` gives another
    /// for becomes that other, and so does each value in a row, however deep (`Value::change_all`): whether one
    /// changed. The slots are given in their order and each once, and the list is gone down once for them all: no
    /// other row is read, and a slot with no row is passed over. The rows of a list nothing else holds are changed
    /// where they are, and of one something else holds too, which keeps what it had, the nodes a row changes in are
    /// made again and the others stay shared. A row found by another key once it is changed is found by it, and
    /// the indexes of the fields and of the orders the list was asked by are carried for each row that changed, as
    /// `set` carries them for one: a row ranked where it was leaves an order as it is.
    pub fn change(&mut self, slots: Option<&[Slot]>, rule: &impl Fn(&Value) -> Option<Value>) -> bool {
        let numbers: Option<Vec<u64>> = slots.map(|slots| slots.iter().map(|slot| slot.0).collect());
        let (keyed, beside) = (self.0.index.get().is_some(), self.0.indexed_beside());
        let mut rows = Rows { rule, keyed, moved: Vec::new(), beside, changed: Vec::new() };
        let rekeyed = |index: &Index, moved: Vec<(u64, Option<RowKey>, Option<RowKey>)>| {
            moved.into_iter().fold(index.clone(), |index, (number, gone, came)| moved_key(&index, number, gone, came))
        };
        let carry = |fields: Option<&mut Fields>, orders: Option<&mut Vec<OrderIndex>>, rows: &Rows<_>| {
            let (mut fields, mut orders) = (fields, orders);
            for (number, was, now) in &rows.changed {
                if let Some(fields) = fields.as_deref_mut() {
                    carry_fields(fields, *number, Some(was), Some(now));
                }
                if let Some(orders) = orders.as_deref_mut() {
                    carry_orders(orders, *number, Some(was), Some(now));
                }
            }
        };
        if let Some(own) = Arc::get_mut(&mut self.0) {
            let any = own.rows.change(numbers.as_deref(), &mut rows);
            let fields = own.fields.get_mut().map(|fields| fields.get_mut().unwrap_or_else(PoisonError::into_inner));
            let orders = own.orders.get_mut().map(|orders| orders.get_mut().unwrap_or_else(PoisonError::into_inner));
            carry(fields, orders, &rows);
            if !rows.moved.is_empty()
                && let Some(index) = own.index.get_mut()
            {
                *index = rekeyed(index, rows.moved);
            }
            return any;
        }
        let mut made = self.0.rows.clone();
        let any = made.change(numbers.as_deref(), &mut rows);
        if any {
            let walked = self.0.walked.load(Ordering::Relaxed);
            let fields = self.0.fields.get().map(|fields| fields.lock().unwrap_or_else(PoisonError::into_inner));
            let orders = self.0.orders.get().map(|orders| orders.lock().unwrap_or_else(PoisonError::into_inner));
            // An index of a field or of an order that was asked for and holds nothing is not carried.
            let mut fields = fields.map(|held| held.clone()).filter(|fields| !fields.is_empty());
            let mut orders = orders.map(|held| held.clone()).filter(|orders| !orders.is_empty());
            carry(fields.as_mut(), orders.as_mut(), &rows);
            let index = self.0.index.get().map(|index| rekeyed(index, rows.moved));
            *self = List::with_indexes(made, index, fields, orders);
            self.0.walked.store(walked, Ordering::Relaxed);
        }
        any
    }

    /// This list with the value at a place replaced, where it has one: one nothing else holds, and that no index was made
    /// of, is changed where it is, so a table worked out one value after another copies nothing.
    #[must_use]
    pub fn with(mut self, at: usize, value: Value) -> Option<List> {
        let slot = self.slot_at(at)?;
        let plain = Arc::get_mut(&mut self.0).filter(|inner| inner.plain());
        let Some(inner) = plain else { return Some(self.set(slot, value)) };
        inner.rows.put(slot.0, value);
        Some(self)
    }

    /// This list with the values at so many places from one on replaced by others, as a write of items says: a value that
    /// takes the place of another goes in its slot, those left without one are taken away, and those there is no place
    /// for are put after them: at the end of the list as `push` puts them, and anywhere else between two rows, a few of
    /// them numbered into the room the two leave, so the list keeps its indexes, and more than there is room for joined
    /// to the rows before and the rows after.
    #[must_use]
    pub fn spliced(&self, at: usize, gone: usize, came: &[Value]) -> List {
        let at = at.min(self.len());
        let gone = gone.min(self.len() - at);
        let kept = gone.min(came.len());
        let mut next = self.clone();
        for (place, value) in (at..).zip(&came[..kept]) {
            if let Some(slot) = next.slot_at(place) {
                next = next.set(slot, value.clone());
            }
        }
        for _ in kept..gone {
            if let Some(slot) = next.slot_at(at + kept) {
                next = next.remove(slot);
            }
        }
        let more = &came[kept..];
        if more.is_empty() {
            return next;
        }
        if at + kept == next.len() {
            return more.iter().fold(next, |list, value| list.pushed(value.clone()));
        }
        // A few values between two rows that have room for them are numbered into it, and the list keeps its indexes.
        if next.takes_in(more.len())
            && let Some(room) = next.room_before(at + kept, more.len())
        {
            let numbered = numbers(room.first, room.step).zip(more);
            return numbered.fold(next, |list, (number, value)| list.with_row(number, None, Some(value.clone())));
        }
        let after = next.slice(at + kept, next.len());
        next.slice(0, at + kept).concat(&more.iter().cloned().collect()).concat(&after)
    }

    /// The values from a place to the one before another, of those that are there, as a list of their own, which shares
    /// with this one all but the few next to the two places.
    #[must_use]
    pub fn slice(&self, from: usize, to: usize) -> List {
        if from == 0 && to >= self.len() {
            return self.clone();
        }
        if from >= to.min(self.len()) {
            return List::empty().clone();
        }
        List::of(self.0.rows.slice(from, to), None)
    }

    /// How many values `slice` copies at most to make a list of so many.
    #[must_use]
    pub fn sliced(count: usize) -> usize {
        count.min(2 * SMALL)
    }

    /// This list and then another, which shares with the two all but where they meet. The rows of a list are in the
    /// order of their numbers, so the two are joined as they are when every number of this one is below every number of
    /// the other, as the parts of one list are, `rows.slice(0, 3) + rows.skip(4)`. When they are not, the fewest rows
    /// that stand in the way are numbered again, into the room between the rows before them and after them: the value
    /// put after a long list, the value put before one, and the value put between two parts of one,
    /// `rows.slice(0, 3) + [row] + rows.skip(3)`, each alone. A few values put after a long list, or before one, are
    /// put in it one by one, and it keeps its indexes.
    #[must_use]
    pub fn concat(self, other: &List) -> List {
        if other.is_empty() {
            return self;
        }
        if self.is_empty() {
            return other.clone();
        }
        match self.meeting(other) {
            Meeting::Apart => List::of(self.0.rows.join(&other.0.rows), None),
            Meeting::First(moved) if moved.rows == other.len() && self.takes_in(moved.rows) => {
                other.iter().fold(self, |list, value| list.pushed(value.clone()))
            }
            Meeting::Last(moved) if moved.rows == self.len() && other.takes_in(moved.rows) => {
                let rows = numbers(moved.first, moved.step).zip(self.iter());
                rows.fold(other.clone(), |list, (number, value)| list.with_row(number, None, Some(value.clone())))
            }
            Meeting::First(moved) => {
                let again = numbers(moved.first, moved.step).zip(other.iter().take(moved.rows).cloned());
                let rest = other.0.rows.slice(moved.rows, other.len());
                List::of(self.0.rows.join(&Tree::from_sorted(again)).join(&rest), None)
            }
            Meeting::Last(moved) => {
                let kept = self.len() - moved.rows;
                let last = self.0.rows.iter_from(kept).map(|(_, value)| value.clone());
                let again = Tree::from_sorted(numbers(moved.first, moved.step).zip(last));
                List::of(self.0.rows.slice(0, kept).join(&again).join(&other.0.rows), None)
            }
            Meeting::Both => self.iter().chain(other.iter()).cloned().collect(),
        }
    }

    /// How many values `concat` gives another number to put this list before another: one when it gives none.
    #[must_use]
    pub fn joined(&self, other: &List) -> usize {
        if self.is_empty() || other.is_empty() {
            return 0;
        }
        match self.meeting(other) {
            Meeting::Apart => 1,
            Meeting::Last(moved) | Meeting::First(moved) => moved.rows,
            Meeting::Both => self.len() + other.len(),
        }
    }

    // Whether so many values are few enough to be put in this list one by one, which keeps its indexes, and not joined
    // to it, which makes them again when they are asked for. One with an index of a field or of an order brings it on
    // for each value put, which costs more than making it again for many.
    fn takes_in(&self, many: usize) -> bool {
        let indexed = self.0.fields.get().is_some() || self.0.orders.get().is_some();
        many <= self.len() / if indexed { 64 } else { 4 }
    }

    // How this list is put before another: which rows are numbered again, the fewest there is room for.
    fn meeting(&self, other: &List) -> Meeting {
        let (Some((last, _)), Some((first, _))) = (self.0.rows.last(), other.0.rows.nth(0)) else {
            return Meeting::Apart;
        };
        if last < first {
            return Meeting::Apart;
        }
        // The rows of each that stand among the rows of the other.
        let tail = self.len() - self.0.rows.rank(first);
        let head = other.0.rows.rank(&(last + 1));
        let below = widened(tail, self.len(), |rows| self.room_below(rows, *first));
        let above = widened(head, other.len(), |rows| other.room_above(rows, *last));
        match (below, above) {
            // Of as many on either side, a whole list put after the other keeps the other as it is, as a push does.
            (Some(below), Some(above)) if above.rows < below.rows => Meeting::First(above),
            (Some(below), Some(above)) if above.rows == below.rows && above.rows == other.len() => {
                Meeting::First(above)
            }
            (Some(below), _) => Meeting::Last(below),
            (None, Some(above)) => Meeting::First(above),
            (None, None) => Meeting::Both,
        }
    }

    // The numbers of the last so many rows of this list, given again below a number: spread between the row before
    // them and that number, or, of the whole list, a step apart down from it. None when there is no room.
    fn room_below(&self, rows: usize, bound: u64) -> Option<Moved> {
        let many = u64::try_from(rows).ok()?;
        let Some(before) = (self.len() - rows).checked_sub(1) else {
            let first = bound.checked_sub(STEP.checked_mul(many)?)?;
            return Some(Moved { rows, first, step: STEP });
        };
        let (low, _) = self.0.rows.nth(before)?;
        between(*low, bound, many).map(|(first, step)| Moved { rows, first, step })
    }

    // The numbers of the first so many rows of this list, given again above a number: spread between that number and
    // the row after them, or, of the whole list, a step apart up from it. None when there is no room.
    fn room_above(&self, rows: usize, bound: u64) -> Option<Moved> {
        let many = u64::try_from(rows).ok()?;
        let Some((high, _)) = self.0.rows.nth(rows) else {
            let last = bound.checked_add(STEP.checked_mul(many)?)?;
            return (last < END).then_some(Moved { rows, first: bound + STEP, step: STEP });
        };
        between(bound, *high, many).map(|(first, step)| Moved { rows, first, step })
    }

    // The numbers of so many rows put before the row at a place, between it and the row before it. None at either end
    // of the list, where rows are put as `concat` puts them, and when the two rows have no room between them, as where
    // rows were put again and again.
    fn room_before(&self, at: usize, rows: usize) -> Option<Moved> {
        let (low, _) = self.0.rows.nth(at.checked_sub(1)?)?;
        let (high, _) = self.0.rows.nth(at)?;
        between(*low, *high, u64::try_from(rows).ok()?).map(|(first, step)| Moved { rows, first, step })
    }
}

// So many numbers between two, the first and how far apart: a step, or as far as the room between the two leaves them.
// None when there is no room.
fn between(low: u64, high: u64, many: u64) -> Option<(u64, u64)> {
    let step = (high.checked_sub(low)? / (many + 1)).min(STEP);
    (step > 0).then_some((low + step, step))
}

// How a list is put before another, as `List::meeting` finds.
enum Meeting {
    // Every number of the first is below every number of the second: nothing is numbered again.
    Apart,
    // The last rows of the first are numbered again, below the first number of the second.
    Last(Moved),
    // The first rows of the second are numbered again, above the last number of the first.
    First(Moved),
    // There is no room on either side: the rows of both are numbered again.
    Both,
}

// Rows numbered again: how many, the number of the first, and how far each is from the one before.
#[derive(Clone, Copy)]
struct Moved {
    rows: usize,
    first: u64,
    step: u64,
}

// The fewest rows at an end of a list that there is room to number again: those that must be, `must`, and, when the
// room they have is used up, as many more of the rows next to them as it takes to leave them all `SPREAD` apart, twice
// as many at each try, so a place where values are put again and again is given room less and less often.
fn widened(must: usize, len: usize, room: impl Fn(usize) -> Option<Moved>) -> Option<Moved> {
    if let Some(moved) = room(must) {
        return Some(moved);
    }
    let mut more = 16;
    loop {
        let rows = (must + more).min(len);
        if let Some(moved) = room(rows).filter(|moved| moved.step >= SPREAD) {
            return Some(moved);
        }
        if rows == len {
            return None;
        }
        more *= 2;
    }
}

/// How many values two runs share at the start and, of those after them, at the end, `same` saying of two that they are
/// one. A write copies a list and replaces, adds, or takes away the values it touches, so what lies between is what it
/// wrote.
#[must_use]
pub fn shared_ends<T>(prev: &[T], next: &[T], same: impl Fn(&T, &T) -> bool) -> (usize, usize) {
    let mut head = 0;
    while head < prev.len() && head < next.len() && same(&prev[head], &next[head]) {
        head += 1;
    }
    let mut tail = 0;
    while tail < prev.len() - head
        && tail < next.len() - head
        && same(&prev[prev.len() - 1 - tail], &next[next.len() - 1 - tail])
    {
        tail += 1;
    }
    (head, tail)
}

// The rows of the parts of a joined list are numbered apart, each part's from its place times two to this many. A list
// numbers its rows below that, `STEP` apart from the middle on: one given a row each millisecond reaches the end of
// the numbers in a year, and is then numbered again.
const PART_BITS: u32 = 48;

/// Several lists read as one, the rows of the first and then those of the next, as a window of a node of a cluster reads
/// the rows of every node: kept, so the next reading costs the rows that changed in any of them since and not the rows
/// there are, and the indexes the list was given go on with it.
#[derive(Clone, Debug, Default)]
pub struct Joined {
    parts: Vec<List>,
    list: List,
}

impl Joined {
    /// The lists as one, as they are now.
    pub fn of(&mut self, parts: &[&List]) -> List {
        if self.parts.len() != parts.len() || !self.follow(parts) {
            self.parts = parts.iter().map(|part| (*part).clone()).collect();
            let numbered = parts.iter().enumerate().flat_map(|(at, part)| {
                part.0.rows.iter().map(move |(number, row)| (joined_number(at, *number), row.clone()))
            });
            self.list = List::of(Tree::from_sorted(numbered), None);
        }
        self.list.clone()
    }

    // The list brought to what the parts are now, by the rows that changed: false when they are so many that making it
    // again costs less.
    fn follow(&mut self, parts: &[&List]) -> bool {
        let most = self.list.len() / CARRIED + SMALL;
        let mut changes: Vec<(u64, Option<Value>, Option<Value>)> = Vec::new();
        for (at, (was, now)) in self.parts.iter().zip(parts).enumerate() {
            if was.same(now) {
                continue;
            }
            // Two rows are held apart by what they are, but one shared by both versions, which costs nothing to compare.
            let Some(found) = now.0.rows.changes_from(&was.0.rows, most, |a, b| a == b) else { return false };
            changes.extend(found.into_iter().map(|(number, was, now)| (joined_number(at, number), was, now)));
        }
        if changes.len() > most {
            return false;
        }
        for (number, was, now) in changes {
            self.list = self.list.with_row(number, was.as_ref(), now);
        }
        self.parts = parts.iter().map(|part| (*part).clone()).collect();
        true
    }
}

fn joined_number(part: usize, number: u64) -> u64 {
    ((part as u64) << PART_BITS) | number
}

impl PartialEq for List {
    fn eq(&self, other: &List) -> bool {
        self.same(other) || (self.len() == other.len() && self.iter().eq(other.iter()))
    }
}

impl<const N: usize> PartialEq<[Value; N]> for List {
    fn eq(&self, other: &[Value; N]) -> bool {
        self.len() == N && self.iter().eq(other.iter())
    }
}

impl PartialEq<[Value]> for List {
    fn eq(&self, other: &[Value]) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

/// The value at a place, as a slice gives it: a place past the end is a mistake of the caller.
impl std::ops::Index<usize> for List {
    type Output = Value;

    fn index(&self, at: usize) -> &Value {
        self.get(at).unwrap_or_else(|| panic!("no value at {at} of a list of {}", self.len()))
    }
}

impl From<Vec<Value>> for List {
    fn from(values: Vec<Value>) -> List {
        // The empty list is one, shared by every list made empty.
        if values.is_empty() {
            return EMPTY.clone();
        }
        List::of(Tree::from_vec(values, FIRST, STEP), None)
    }
}

impl FromIterator<Value> for List {
    fn from_iter<I: IntoIterator<Item = Value>>(values: I) -> List {
        let tree = Tree::from_sorted(numbers(FIRST, STEP).zip(values));
        if tree.is_empty() {
            return EMPTY.clone();
        }
        List::of(tree, None)
    }
}

impl<'a> IntoIterator for &'a List {
    type Item = &'a Value;
    type IntoIter = Box<dyn ExactSizeIterator<Item = &'a Value> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::{END, Joined, List, STEP, Slot, Tree, same_row, shared_ends};
    use crate::value::{Rec, Value};

    fn row(id: i64, n: i64) -> Value {
        Value::Rec(Rec::sorted(vec![("id".into(), Value::Int(id)), ("n".into(), Value::Int(n))]))
    }

    fn numbers(seed: u64) -> impl FnMut(u64) -> u64 {
        let mut state = seed;
        move |below| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        }
    }

    // Every row of a list that answers to a key.
    fn answering(list: &List, key: &Value) -> Vec<Slot> {
        list.find_each(std::slice::from_ref(key)).into_iter().map(|(slot, _)| slot).collect()
    }

    // A list of 500 rows. One no index was made of, as a list read from bytes is; one asked for a row by its key alone,
    // as most lists of a state are, which has the index of its keys; and one asked by a field and in an order too,
    // which has an index of each.
    fn made((keyed, indexed): (bool, bool)) -> List {
        let list: List = (0..500).map(|n| row(n, n % 7)).collect();
        if keyed {
            assert!(list.find(&Value::Int(3)).is_some() && list.find(&Value::Int(4)).is_some());
        }
        if indexed {
            assert_eq!(list.found("n", &Value::Int(3)).rows.len(), 71);
            assert_eq!(list.in_order("n", &[], false, 0, 2).len(), 2);
        }
        assert_eq!(list.0.index.get().is_some(), keyed);
        assert_eq!((list.0.fields.get().is_some(), list.0.orders.get().is_some()), (indexed, indexed));
        list
    }

    // Rows changed where they are are the rows replaced one by one: in their slots, found by their keys and by a
    // field, whichever indexes were made of the list, whether all of them change, some, one, or none. Each row asked
    // for is changed once. A list something else holds keeps what it had, and the one changed shares with it what no
    // changed row is in. A list nothing else holds is changed in its own memory, whichever indexes were made of it.
    // A row changed to another key is found by it, and no more by the one it had.
    #[test]
    fn rows_changed_where_they_are_are_the_rows_replaced_one_by_one() {
        let id = |row: &Value| match row.field("id") {
            Some(Value::Int(id)) => *id,
            _ => panic!("a row"),
        };
        let place = |list: &List, run: usize| list.runs().nth(run).map(<[Value]>::as_ptr);
        for kind in [(false, false), (true, false), (true, true)] {
            let (keyed, indexed) = kind;
            let before = made(kind).to_vec();
            for step in [1, 3, 100, 499, 1_000] {
                let asked = |row: &Value| matches!(row, Value::Rec(_)) && id(row) % step == step - 1;
                let count = before.iter().filter(|row| asked(row)).count();
                let mut list = made(kind);
                let other = list.clone();
                let mut one_by_one = list.clone();
                for (at, held) in before.iter().enumerate().filter(|(_, row)| asked(row)) {
                    one_by_one = one_by_one.set(one_by_one.slot_at(at).expect("a slot"), row(id(held), 9));
                }
                assert_eq!(
                    list.change(None, &|held| asked(held).then(|| row(id(held), 9))),
                    count > 0,
                    "one in {step}"
                );
                assert_eq!(list, one_by_one);
                assert_eq!(other.to_vec(), before);
                assert_eq!(list.changes_from(&other, 500).map(|rows| rows.len()), Some(count));
                assert_eq!(list.0.index.get().is_some(), keyed);
                assert_eq!((list.0.fields.get().is_some(), list.0.orders.get().is_some()), (indexed, indexed));
                assert_eq!(list.found("n", &Value::Int(9)).rows.len(), count);
                assert_eq!(list.in_order("n", &[], true, 0, 500), one_by_one.in_order("n", &[], true, 0, 500));
                for at in [0, 1, 250, 499] {
                    assert_eq!(list.slot_at(at), other.slot_at(at));
                    let key = Value::Int(i64::try_from(at).expect("a number"));
                    assert_eq!(list.find(&key), other.find(&key));
                }
                // The first rows are in a node of their own: made again when one of them changed, and shared if not.
                let first = before.iter().take(8).any(asked);
                assert_eq!(place(&list, 0) == place(&other, 0), !first, "one in {step}");
                // The same rows by their slots, and a rule that changes every row it is given: no other row is
                // given to it. A slot whose row is gone is passed over.
                let every = |held: &Value| matches!(held, Value::Rec(_)).then(|| row(id(held), 9));
                let mut named = made(kind);
                let was = place(&named, 0);
                let slots: Vec<Slot> = named.rows().filter(|(_, row)| asked(row)).map(|(slot, _)| slot).collect();
                assert_eq!(named.change(Some(&slots), &every), count > 0, "one in {step}");
                assert_eq!(named, one_by_one);
                assert_eq!(named.changes_from(&other, 500).map(|rows| rows.len()), Some(count));
                assert_eq!(named.0.index.get().is_some(), keyed);
                assert_eq!((named.0.fields.get().is_some(), named.0.orders.get().is_some()), (indexed, indexed));
                assert_eq!(named.found("n", &Value::Int(9)).rows.len(), count);
                assert_eq!(named.in_order("n", &[], true, 0, 500), one_by_one.in_order("n", &[], true, 0, 500));
                // Nothing else holds it: its rows change in their own memory, whichever indexes were made of it.
                assert_eq!(place(&named, 0), was, "one in {step}");
                if let Some(gone) = slots.first() {
                    let mut without = made(kind).remove(*gone);
                    assert_eq!(without.change(Some(&slots), &every), count > 1, "one in {step}");
                    assert_eq!(without, one_by_one.remove(*gone));
                }
            }
            // Its own memory, when nothing else holds the list.
            let mut alone = made(kind);
            let (was, slot) = (place(&alone, 0), alone.slot_at(7).expect("a slot"));
            let of = |asked: i64, next: i64| {
                move |held: &Value| (matches!(held, Value::Rec(_)) && id(held) == asked).then(|| row(next, 5))
            };
            assert!(alone.change(None, &of(7, 7)));
            assert_eq!((place(&alone, 0), alone.0.index.get().is_some()), (was, keyed));
            assert_eq!((alone.0.fields.get().is_some(), alone.0.orders.get().is_some()), (indexed, indexed));
            // The row left the rows its field was found with, and is one of those it is found with now.
            let with = |n: i64| alone.found("n", &Value::Int(n)).rows.len();
            assert_eq!((with(0), with(5)), (71, 72));
            assert_eq!((alone.len(), alone.get(7), alone.get(8)), (500, Some(&row(7, 5)), Some(&before[8])));
            assert_eq!(alone.find(&Value::Int(7)), Some(slot));
            assert!(!alone.change(None, &of(900, 900)));
            assert_eq!(place(&alone, 0), was);
            // Another key, in a list of its own and then in one something else holds.
            assert!(alone.change(None, &of(7, 900)));
            assert_eq!((alone.find(&Value::Int(7)), alone.find(&Value::Int(900))), (None, Some(slot)));
            let other = alone.clone();
            assert!(alone.change(None, &of(900, 7)));
            assert_eq!((alone.find(&Value::Int(7)), alone.find(&Value::Int(900))), (Some(slot), None));
            assert_eq!((other.find(&Value::Int(7)), other.find(&Value::Int(900))), (None, Some(slot)));
            // A value in a row that the row is found by: once it is changed, the row is found by the one it has.
            let inside = |was: i64, now: i64| move |held: &Value| (*held == Value::Int(was)).then_some(Value::Int(now));
            let slot = alone.slot_at(250).expect("a slot");
            assert!(alone.change(None, &inside(250, 901)));
            assert_eq!((alone.find(&Value::Int(250)), alone.find(&Value::Int(901))), (None, Some(slot)));
            let other = alone.clone();
            assert!(alone.change(None, &inside(901, 250)));
            assert_eq!((alone.find(&Value::Int(250)), alone.find(&Value::Int(901))), (Some(slot), None));
            assert_eq!((other.find(&Value::Int(250)), other.find(&Value::Int(901))), (None, Some(slot)));
        }
    }

    // Keys found together are the keys found one by one: every row that answers to one of them, with which of them
    // it answers to, the rows in their order, whatever order the keys are given in. A key given twice is answered
    // twice, and one no row has, by none. So it is in a long list, through the index of its keys, and in a short one,
    // which has none; and for a key that is no one key, as a whole row is, which is found by reading the rows.
    #[test]
    fn keys_found_together_are_the_keys_found_one_by_one() {
        for long in [false, true] {
            let count = if long { 300 } else { 20 };
            let ending = count - 1;
            let mut rows: Vec<Value> = (0..count).map(|n| row(n, n % 7)).collect();
            // Two more rows answer to 7, one of them by being it; and a row answers to a text.
            rows.extend([row(7, 1), Value::Int(7), row(12, 3)]);
            rows.push(Value::Rec(Rec::sorted(vec![("id".into(), Value::text("seven")), ("n".into(), Value::Int(0))])));
            let list: List = rows.into_iter().collect();
            assert_eq!(list.len() < super::SMALL, !long);
            let int = Value::Int;
            let sets: [Vec<Value>; 5] = [
                vec![int(ending), int(7), int(900), int(12), int(7), Value::text("seven"), Value::text("7")],
                vec![row(5, 5), int(ending), Value::None, row(7, 1), int(0)],
                (0..=ending).rev().map(int).collect(),
                vec![row(5, 5), Value::List(List::default())],
                Vec::new(),
            ];
            for keys in &sets {
                let mut one_by_one: Vec<(Slot, usize)> = Vec::new();
                for (at, key) in keys.iter().enumerate() {
                    one_by_one.extend(list.rows().filter(|(_, row)| same_row(row, key)).map(|(slot, _)| (slot, at)));
                }
                one_by_one.sort_unstable();
                assert_eq!(list.find_each(keys), one_by_one, "{long}, {keys:?}");
            }
            // Three rows answer to 7 and two to 12, each for each time the key is given; none to what no row is.
            let found = list.find_each(&sets[0]);
            let count = |at: usize| found.iter().filter(|(_, of)| *of == at).count();
            assert_eq!([0, 1, 2, 3, 4, 5, 6].map(count), [1, 3, 0, 2, 3, 1, 0]);
            // A long list asked for keys makes its index at once, as one a write asks does.
            assert_eq!(list.0.index.get().is_some(), long);
        }
    }

    // Rows replaced together are in their slots, found by their keys and by a field, and leave the list they were
    // replaced in as it was, whether few of them change or most.
    #[test]
    fn rows_replaced_together_are_the_rows_replaced_one_by_one() {
        for kind in [(false, false), (true, false), (true, true)] {
            let (keyed, indexed) = kind;
            let before = made(kind).to_vec();
            // Every row, one in three, exactly a quarter of them, which are many, one fewer, which are few, and five.
            for places in [
                (0..500).collect::<Vec<usize>>(),
                (0..500).step_by(3).collect(),
                (0..500).step_by(4).collect(),
                (0..496).step_by(4).collect(),
                (0..500).step_by(100).collect(),
            ] {
                let list = made(kind);
                let changed: Vec<(usize, Value)> =
                    places.iter().map(|at| (*at, row(i64::try_from(*at).expect("a number"), 9))).collect();
                let mut one_by_one = list.clone();
                for (at, value) in &changed {
                    one_by_one = one_by_one.set(one_by_one.slot_at(*at).expect("a slot"), value.clone());
                }
                let count = changed.len();
                let slots = |list: &List, changed: Vec<(usize, Value)>| -> Vec<(Slot, Value)> {
                    changed.into_iter().map(|(at, value)| (list.slot_at(at).expect("a slot"), value)).collect()
                };
                let together = list.clone().set_each(slots(&list, changed));
                assert_eq!(together, one_by_one);
                // The list changed is the one it was, and the one made differs from it by the rows given alone.
                assert_eq!(list.to_vec(), before);
                assert_eq!(together.changes_from(&list, 500).map(|rows| rows.len()), Some(count));
                // The indexes made of a list go on to the one made of it, however many of its rows change.
                assert_eq!(together.0.index.get().is_some(), keyed);
                assert_eq!(together.0.fields.get().is_some(), indexed);
                assert_eq!(together.0.orders.get().is_some(), indexed);
                assert_eq!(together.found("n", &Value::Int(9)).rows.len(), count);
                assert_eq!(together.in_order("n", &[], true, 0, 500), one_by_one.in_order("n", &[], true, 0, 500));
                for at in [0, 1, 250, 499] {
                    assert_eq!(together.slot_at(at), list.slot_at(at));
                    let key = Value::Int(i64::try_from(at).expect("a number"));
                    assert_eq!(together.find(&key), list.find(&key));
                }
            }
            let list = made(kind);
            // A place given twice holds the value given last, few or many the places, and a row given another key is
            // found by it, and no more by the one it had.
            for many in [2, 300] {
                let slot = |at: usize| list.slot_at(at).expect("a slot");
                let twice: Vec<(Slot, Value)> =
                    (0..many).flat_map(|at| [(slot(at), row(0, 1)), (slot(at), row(0, 2))]).collect();
                let together = list.clone().set_each(twice);
                assert!((0..many).all(|at| together.to_vec()[at] == row(0, 2)));
                assert_eq!(together.to_vec()[many..], before[many..]);
                assert_eq!(answering(&together, &Value::Int(0)).len(), many);
                assert!(together.find(&Value::Int(1)).is_none() && together.find(&Value::Int(499)).is_some());
            }
            assert_eq!(list.to_vec(), before);
            // A list nothing else holds, and that no index of a field or of an order was made of, is changed where it
            // is: the rows it had are the ones it has, the row given among them, and it keeps the index of its keys.
            let place = |list: &List| list.runs().next().map(<[Value]>::as_ptr);
            let (was, slot) = (place(&list), list.slot_at(7).expect("a slot"));
            let alone = list.set_each(vec![(slot, row(7, 5))]);
            assert_eq!((place(&alone) == was, alone.0.index.get().is_some()), (!indexed, keyed));
            assert_eq!((alone.len(), alone.get(7), alone.get(8)), (500, Some(&row(7, 5)), Some(&before[8])));
            assert_eq!(alone.find(&Value::Int(7)), Some(slot));
        }
    }

    // Lists read as one are, after every change of any of them, what putting one after another gives, a row of it found
    // by its key and by a field as in that one; and what did not change is the same list.
    #[test]
    fn joined_lists_are_the_lists_one_after_another_through_every_change() {
        let mut draw = numbers(5);
        let mut parts: Vec<List> = [(0, 300), (1, 0), (2, 40)]
            .iter()
            .map(|(at, size)| (0..*size).map(|n| row(n * 3 + at, n % 7)).collect())
            .collect();
        let mut joined = Joined::default();
        for step in 0..400 {
            for _ in 0..draw(4) {
                // Each list has its own keys, as the rows of a node do.
                let key = i64::try_from(draw(900)).expect("a number");
                let at = usize::try_from(key % 3).expect("a place");
                let list = &parts[at];
                parts[at] = match (draw(3), list.find(&Value::Int(key))) {
                    (0, Some(slot)) => list.remove(slot),
                    (_, Some(slot)) => list.set(slot, row(key, i64::try_from(draw(7)).expect("a number"))),
                    (_, None) => list.push(row(key, 1)),
                };
            }
            // Now and then one is another list altogether, as a copy sent whole is.
            if draw(50) == 0 {
                parts[1] = (0..i64::try_from(draw(100)).expect("a size")).map(|n| row(n * 3 + 1, n % 7)).collect();
            }
            let list = joined.of(&parts.iter().collect::<Vec<_>>());
            let whole: List = parts.iter().flat_map(List::iter).cloned().collect();
            assert_eq!(list, whole, "step {step}");
            let key = Value::Int(i64::try_from(draw(900)).expect("a number"));
            assert_eq!(list.find(&key).map(|slot| list.place(slot)), whole.find(&key).map(|slot| whole.place(slot)));
            let seven = Value::Int(i64::try_from(draw(7)).expect("a number"));
            assert_eq!(list.holding("n", &seven), whole.holding("n", &seven));
            assert!(joined.of(&parts.iter().collect::<Vec<_>>()).same(&list));
        }
    }

    #[test]
    fn a_row_is_found_by_its_key_as_a_scan_finds_it_through_every_change() {
        let mut draw = numbers(3);
        let mut list: List = (0..200).map(|n| row(n, n)).collect();
        let mut model: Vec<Value> = list.to_vec();
        for step in 0..4_000 {
            let key = Value::Int(i64::try_from(draw(300)).expect("a number"));
            let found = list.find(&key);
            let place = model.iter().position(|row| same_row(row, &key));
            assert_eq!(found.map(|slot| list.place(slot)), place, "step {step}");
            // Those of one key are found together, and none of the others is read once there is an index.
            let all: Vec<usize> = answering(&list, &key).into_iter().map(|slot| list.place(slot)).collect();
            let scan = model.iter().enumerate().filter(|(_, row)| same_row(row, &key)).map(|(at, _)| at);
            assert!(all.iter().copied().eq(scan), "step {step}");
            assert_eq!(list.look_for(&key), (found, 0), "step {step}");
            match (draw(6), found) {
                (0, Some(slot)) => {
                    list = list.remove(slot);
                    model.remove(place.expect("a place"));
                }
                (1, Some(slot)) => {
                    // A row put in another's place, under its own key, which may be another row's too.
                    let other = row(i64::try_from(draw(300)).expect("a number"), 0);
                    list = list.set(slot, other.clone());
                    model[place.expect("a place")] = other;
                }
                (2, _) => {
                    let new = row(i64::try_from(draw(300)).expect("a number"), 1);
                    list = if step % 2 == 0 { list.push(new.clone()) } else { list.pushed(new.clone()) };
                    model.push(new);
                }
                (3, _) => {
                    let more: Vec<Value> =
                        (0..3).map(|n| row(i64::try_from(draw(300)).expect("a number"), n)).collect();
                    let few = List::from(more.clone());
                    if step % 2 == 0 {
                        list = list.concat(&few);
                        model.extend(more);
                    } else {
                        list = few.concat(&list);
                        model.splice(0..0, more);
                    }
                }
                _ => {}
            }
            assert_eq!(list.len(), model.len());
        }
        assert!(list.iter().eq(model.iter()));
        assert_eq!(list.get(5), model.get(5));
    }

    // A list taken apart and put together at its ends holds what a vector does, and goes on being changed as one made
    // whole does.
    #[test]
    fn a_part_of_a_list_is_that_of_a_vector_and_grows_at_either_end() {
        let mut draw = numbers(11);
        let mut next = 5_000;
        let mut list: List = (0..next).map(Value::Int).collect();
        let mut model = list.to_vec();
        for step in 0..4_000 {
            let len = model.len();
            let (from, to) = match draw(5) {
                0 => (1, len),
                1 => (0, len.saturating_sub(1)),
                2 if step % 50 == 0 => {
                    let from = usize::try_from(draw(len as u64 + 1)).expect("a place");
                    (from, from + usize::try_from(draw(len as u64 + 1)).expect("a place"))
                }
                _ => (0, len + 1),
            };
            list = list.slice(from, to);
            model = model.into_iter().skip(from).take(to.saturating_sub(from)).collect();
            let many = if draw(40) == 0 { 700 } else { 1 };
            let more: Vec<Value> = (next..next + many).map(Value::Int).collect();
            next += many;
            if draw(2) == 0 {
                list = List::from(more.clone()).concat(&list);
                model.splice(0..0, more);
            } else {
                list = list.concat(&more.clone().into());
                model.extend(more);
            }
            if let Some(slot) = list.slot_at(model.len() / 2) {
                assert_eq!(list.place(slot), model.len() / 2);
                list = list.set(slot, Value::Int(-1));
                let at = model.len() / 2;
                model[at] = Value::Int(-1);
            }
            assert_eq!((list.len(), list.first(), list.last()), (model.len(), model.first(), model.last()));
            if step % 100 == 0 {
                assert!(list.iter().eq(model.iter()), "step {step}");
            }
        }
    }

    // What a program that takes a list apart from its head copies does not grow with the list.
    #[test]
    fn a_list_without_its_first_shares_the_rest() {
        let list: List = (0..100_000).map(Value::Int).collect();
        let rest = list.slice(1, usize::MAX);
        assert_eq!(rest.changes_from(&list, 1).map(|changed| changed.len()), Some(1));
        let again = List::from(vec![Value::Int(-1)]).concat(&rest);
        assert_eq!((again.len(), again.first()), (100_000, Some(&Value::Int(-1))));
        assert_eq!(again.changes_from(&rest, 1).map(|changed| changed.len()), Some(1));
    }

    // The rows a write touched are found without reading the others: of a list of a hundred thousand, the one row put
    // in, changed, or taken away, and no row of a list that is the one before.
    #[test]
    fn the_rows_apart_from_an_earlier_list_are_those_a_write_touched() {
        let list: List = (0..100_000).map(|n| row(n, n)).collect();
        assert_eq!(list.apart_from(&list.clone()), Some(Vec::new()));
        let pushed = list.push(row(-1, 0));
        assert_eq!(pushed.apart_from(&list), Some(vec![pushed.slot_at(100_000).expect("a slot")]));
        let slot = list.slot_at(70_000).expect("a slot");
        assert_eq!(list.set(slot, row(70_000, 1)).apart_from(&list), Some(vec![slot]));
        assert_eq!(list.remove(slot).apart_from(&list), Some(vec![slot]));
        // A row made again with what it held is not the same one, and is one a write touched: who reads it tells.
        assert_eq!(list.set(slot, row(70_000, 70_000)).apart_from(&list), Some(vec![slot]));
        // A list made again holds its rows in the slots a list made whole gives them, so the rows it kept as they
        // were are the same ones in the same slots, and those apart are the ones it changed.
        let again: List = list.iter().map(|held| if *held == row(5, 5) { row(5, 6) } else { held.clone() }).collect();
        assert_eq!(again.apart_from(&list), Some(vec![list.slot_at(5).expect("a slot")]));
        // One that shares too little with the one before is not followed row by row.
        let other: List = (0..100_000).map(|n| row(n, n)).collect();
        assert_eq!(other.apart_from(&list), None);
        let few: List = (0..10).map(|n| row(n, n)).collect();
        let fresh: List = (0..10).map(|n| row(n, n)).collect();
        assert_eq!(fresh.apart_from(&few).map(|slots| slots.len()), Some(10));
    }

    // The rows written again where they were are found as the rows apart are, when nothing else was done to the list:
    // a row that came or went, alone or with as many that went or came, says at once that more was done.
    #[test]
    fn the_rows_written_over_an_earlier_list_are_told_from_rows_that_came_or_went() {
        let list: List = (0..100_000).map(|n| row(n, n)).collect();
        assert_eq!(list.rewritten_from(&list.clone()), Some(Vec::new()));
        let (one, other) = (list.slot_at(70_000).expect("a slot"), list.slot_at(90_000).expect("a slot"));
        let written = list.set(one, row(70_000, 1)).set(other, row(90_000, 2));
        assert_eq!(written.rewritten_from(&list), Some(vec![(one, &row(70_000, 1)), (other, &row(90_000, 2))]));
        assert_eq!(list.push(row(-1, 0)).rewritten_from(&list), None);
        assert_eq!(list.remove(one).rewritten_from(&list), None);
        // As many rows as before, and not in the same slots: a row went and another came, before or after it.
        assert_eq!(list.remove(one).push(row(-1, 0)).rewritten_from(&list), None);
        assert_eq!(list.remove(other).spliced(5, 0, &[row(-1, 0)]).rewritten_from(&list), None);
        assert_eq!(written.remove(other).push(row(-1, 0)).rewritten_from(&list), None);
        // A short list made again holds its rows in the same slots, and the rows it kept are the same ones.
        let few: List = (0..10).map(|n| row(n, n)).collect();
        let again: List = few.iter().map(|held| if *held == row(5, 5) { row(5, 6) } else { held.clone() }).collect();
        assert_eq!(again.rewritten_from(&few), Some(vec![(few.slot_at(5).expect("a slot"), &row(5, 6))]));
        // More rows than a part of the list: it is not followed row by row.
        let fresh: List = (0..100_000).map(|n| row(n, n)).collect();
        assert_eq!(fresh.rewritten_from(&list), None);
    }

    // A list made from another in a way that carries no index is, by the rows the two do not share, one that has
    // them: a row of it is found without reading the others, and its rows by a field and in an order as well. One that
    // shares too little with the other is left as it is.
    #[test]
    fn a_list_made_from_another_follows_it_with_its_indexes() {
        let list: List = (0..10_000).map(|n| row(n, n % 9)).collect();
        // What makes each index: a write that asks for a row, a reader of the rows a field holds, and one of an order.
        assert_eq!(list.find_to_write(&Value::Int(77)), list.slot_at(77));
        assert_eq!(list.many("n", &Value::Int(4)), 1111);
        let order = list.in_order("n", &[], false, 0, 3);
        assert_eq!(order.len(), 3);
        // A part joined to another part, each made by a slice, has none of the three.
        let made = list.slice(0, 500).concat(&[row(-5, 4)].into_iter().collect()).concat(&list.slice(500, 10_000));
        assert_eq!(made.look_for(&Value::Int(9_000)).1, 9_002);
        assert!(made.stamp("n", &Value::Int(4)).is_none());
        // The row put in is the one row apart: every other is in the slot it had.
        let slots = made.apart_from(&list).expect("the slots apart");
        assert_eq!(slots, [made.slot_at(500).expect("a slot")]);
        let next = made.clone().following(&list, &slots);
        assert_eq!(next.to_vec(), made.to_vec());
        assert_eq!(next.look_for(&Value::Int(9_000)), (next.slot_at(9_001), 0));
        assert_eq!(next.look_for(&Value::Int(-5)), (next.slot_at(500), 0));
        assert_eq!(next.look_for(&Value::Int(3)), (next.slot_at(3), 0));
        assert!(next.stamp("n", &Value::Int(4)).is_some());
        assert_eq!(next.many("n", &Value::Int(4)), 1112);
        assert_eq!(next.in_order("n", &[], false, 0, 3).len(), 3);
        // A list that has them is the list itself, and so is one with more rows apart than making them again costs.
        assert!(next.clone().following(&list, &slots).same(&next));
        let parts = list.slice(0, 5_000).concat(&list.slice(5_000, 10_000));
        let far = (0..1_001).fold(parts, |far, at| far.set(far.slot_at(at).expect("a slot"), row(-5, 4)));
        let slots = far.apart_from(&list).expect("the slots apart");
        assert_eq!(slots.len(), 1_001);
        assert_eq!(far.clone().following(&list, &slots).look_for(&Value::Int(9_000)).1, 9_001);
    }

    // A walk that keeps the rows of a key is given every row the first time it asks a list by a field, and the rows the
    // index has under the key from the second, of that list and of the lists a change makes from it: so a list made
    // again each time it is read is never indexed for a walk, and a collection is.
    #[test]
    fn a_walk_is_given_the_rows_under_a_key_the_second_time_a_list_is_asked_by_the_field() {
        let made = || (0..500).map(|n| row(n, n % 9)).collect::<List>();
        let fours = |list: &List| list.iter().filter(|row| row.field("n") == Some(&Value::Int(4))).count();
        let list = made();
        assert!(list.kept_under("n", &Value::Int(4)).is_none());
        assert!(list.stamp("n", &Value::Int(4)).is_none(), "no index is made the first time");
        let under = list.kept_under("n", &Value::Int(4)).expect("the second time");
        assert_eq!((under.len(), fours(&under)), (56, 56));
        // In the order of the list, as going over every row gives them.
        let walked: Vec<Value> = list.iter().filter(|row| row.field("n") == Some(&Value::Int(4))).cloned().collect();
        assert_eq!(under.to_vec(), walked);
        assert_eq!(list.kept_under("n", &Value::Int(77)).map(|none| none.len()), Some(0));
        // One made the same way was not asked, and neither was this one by another field.
        assert!(made().kept_under("n", &Value::Int(4)).is_none());
        assert!(list.kept_under("id", &Value::Int(4)).is_none());
        // What was asked once is known of the list a write makes, and of one that follows it.
        let asked = made();
        assert!(asked.kept_under("n", &Value::Int(4)).is_none());
        let written = asked.set(asked.slot_at(3).expect("a slot"), row(3, 4)).push(row(500, 4));
        assert_eq!(written.kept_under("n", &Value::Int(4)).map(|under| under.len()), Some(58));
        let again = made();
        assert!(again.kept_under("n", &Value::Int(4)).is_none());
        let apart = again.slice(0, 250).concat(&again.slice(250, 500)).following(&again, &[]);
        assert_eq!(apart.kept_under("n", &Value::Int(4)).map(|under| under.len()), Some(56));
        // The index goes on with each change, as that of a flow does.
        let changed = written.set(written.slot_at(4).expect("a slot"), row(4, 5));
        assert_eq!(changed.kept_under("n", &Value::Int(4)).map(|under| under.len()), Some(57));
        assert_eq!(changed.kept_under("n", &Value::Int(4)).map(|under| fours(&under)), Some(57));
        // An index a flow made is one a walk reads the first time.
        let shown = made();
        assert_eq!(shown.found("n", &Value::Int(4)).rows.len(), 56);
        assert_eq!(shown.kept_under("n", &Value::Int(4)).map(|under| under.len()), Some(56));
        // A short list is read as it is however often it is asked, and so is any by what is no key.
        let short: List = (0..20).map(|n| row(n, n % 9)).collect();
        assert!((0..3).all(|_| short.kept_under("n", &Value::Int(4)).is_none()));
        assert!((0..3).all(|_| list.kept_under("n", &Value::List(List::new())).is_none()));
    }

    // A value put anywhere in a list, or taken out of it, by its parts joined again, makes the list a vector with the
    // same done to it is, and gives a few rows other slots, and not the rows on either side: three thousand changes of
    // one value, a quarter of them at one place, give fewer than three rows another slot each.
    #[test]
    fn a_list_joined_from_its_parts_leaves_the_other_rows_their_slots() {
        let mut numbers = numbers(9);
        let mut draw =
            |below: usize| usize::try_from(numbers(u64::try_from(below).expect("a size"))).expect("a number");
        let one = |value: &Value| List::from(vec![value.clone()]);
        let mut list: List = (0..2_000).map(Value::Int).collect();
        let mut held: Vec<Value> = list.to_vec();
        let mut apart = 0;
        for step in 0..3_000 {
            let (at, fresh, was) = (draw(held.len() + 1), Value::Int(10_000 + step), list.clone());
            let (before, after) = (list.slice(0, at), list.slice(at, list.len()));
            match draw(4) {
                // Put between two parts, after the first or before the second.
                0 => {
                    list = before.concat(&one(&fresh)).concat(&after);
                    held.insert(at, fresh);
                }
                1 => {
                    list = before.concat(&one(&fresh).concat(&after));
                    held.insert(at, fresh);
                }
                // Taken out.
                2 if at < held.len() => {
                    list = before.concat(&list.slice(at + 1, list.len()));
                    held.remove(at);
                }
                // Put after the value that was put at one place the last time, as lines are typed.
                _ => {
                    let at = held.iter().rposition(|value| matches!(value, Value::Text(_))).map_or(1_000, |at| at + 1);
                    let typed = Value::text(format!("line {step}"));
                    list = list.slice(0, at).concat(&one(&typed)).concat(&list.slice(at, list.len()));
                    held.insert(at, typed);
                }
            }
            assert_eq!(list.to_vec(), held, "step {step}");
            apart += list.apart_from(&was).map_or(held.len(), |slots| slots.len());
        }
        assert!(apart < 9_000, "{apart} rows were given a slot by 3000 changes of one value");
        // The rows are found by their keys and their places as those of a list made whole are.
        let again: List = held.iter().cloned().collect();
        for at in (0..held.len()).step_by(17) {
            let slot = list.slot_at(at).expect("a slot");
            assert_eq!((list.place(slot), list.row(slot)), (at, again.get(at)));
            assert_eq!(answering(&list, &held[at]).first().copied(), again.find(&held[at]).map(|_| slot));
        }
    }

    // Values put one after another at a place that goes on, as lines are typed, and at one place that stays, as a
    // stack is filled from below, use up the room there: the rows next to it are then numbered again, more of them
    // each time, so twenty thousand values among a hundred thousand number again fewer than ten rows each, the two
    // joins of each counted, and never more than a thousand at once.
    #[test]
    fn values_put_at_one_place_again_and_again_number_again_a_few_rows_each() {
        let one = |at: i64| List::from(vec![Value::Int(at)]);
        for goes_on in [true, false] {
            let mut list: List = (0..100_000).map(Value::Int).collect();
            let (mut again, mut most) = (0, 0);
            for turn in 0..20_000_usize {
                let at = if goes_on { 50_000 + turn } else { 50_000 };
                let (before, after) = (list.slice(0, at), list.slice(at, list.len()));
                let first = before.joined(&one(-1));
                let put = before.concat(&one(-1));
                let moved = first + put.joined(&after);
                (again, most) = (again + moved, most.max(moved));
                list = put.concat(&after);
            }
            assert!(again < 200_000 && most < 1_000, "{again} rows were numbered again, {most} at once");
            assert_eq!(list.len(), 120_000);
            assert_eq!((list.get(49_999), list.get(50_000)), (Some(&Value::Int(49_999)), Some(&Value::Int(-1))));
            assert_eq!(list.get(70_000), Some(&Value::Int(50_000)));
        }
    }

    // A list whose rows have the last numbers there are, or the first, is numbered again by the value put after it,
    // or before it, and two lists with no room on either side are numbered again together: each is the values in
    // their order, found by their places, and takes values at both ends and in the middle after that.
    #[test]
    fn a_list_at_the_end_of_the_numbers_is_numbered_again() {
        let ints = |from: i64, to: i64| (from..to).map(Value::Int).collect::<Vec<_>>();
        let high = List::of(Tree::from_vec(ints(0, 40), END - 41 * STEP, STEP), None);
        let low = List::of(Tree::from_vec(ints(100, 140), 0, 1), None);
        let one = |at: i64| List::from(vec![Value::Int(at)]);
        // One more has room after the last, and the next has none.
        let more = high.push(Value::Int(40)).push(Value::Int(41));
        assert_eq!(more.to_vec(), ints(0, 42));
        assert_eq!(high.clone().pushed(Value::Int(40)).pushed(Value::Int(41)), more);
        assert_eq!(high.clone().concat(&one(40)).concat(&one(41)), more);
        // A value before the first of a list that begins at the first number, and a list before it.
        let before = one(99).concat(&low);
        assert_eq!(before.to_vec(), ints(99, 140));
        assert_eq!(more.clone().concat(&low).to_vec(), [ints(0, 42), ints(100, 140)].concat());
        // Neither has room for the other: both are numbered again.
        let (first, last) = (List::of(Tree::from_vec(ints(0, 40), 0, 1), None), high.push(Value::Int(40)));
        assert_eq!(last.joined(&first), 81);
        let both = last.concat(&first);
        assert_eq!(both.to_vec(), [ints(0, 41), ints(0, 40)].concat());
        for list in [more, before, both] {
            let at = list.len() / 2;
            let next = list.slice(0, at).concat(&one(-1)).concat(&list.slice(at, list.len()));
            let next = one(-2).concat(&next).push(Value::Int(-3));
            let mut held = list.to_vec();
            held.insert(at, Value::Int(-1));
            held.insert(0, Value::Int(-2));
            held.push(Value::Int(-3));
            assert_eq!(next.to_vec(), held);
            assert!((0..held.len()).all(|at| next.slot_at(at).and_then(|slot| next.row(slot)) == Some(&held[at])));
        }
    }

    // What putting a list before another costs is the rows it gives another number: one for a value at either end
    // of a long list or between two parts of one, none for the parts of a list as they were, and the rows of the
    // shorter of two lists that were made apart.
    #[test]
    fn a_list_put_before_another_costs_the_rows_it_numbers_again() {
        let long: List = (0..50_000).map(Value::Int).collect();
        let one = List::from(vec![Value::Int(-1)]);
        assert_eq!((long.joined(&one), one.joined(&long)), (1, 1));
        assert_eq!(long.slice(0, 700).joined(&long.slice(900, 50_000)), 1);
        let (before, after) = (long.slice(0, 20_000), long.slice(20_000, 50_000));
        assert_eq!(before.clone().concat(&one).joined(&after), 1);
        assert_eq!(before.joined(&one.clone().concat(&after)), 1);
        let other: List = (0..300).map(Value::Int).collect();
        assert_eq!((long.joined(&other), other.joined(&long)), (300, 300));
        assert_eq!((long.joined(List::empty()), List::empty().joined(&long)), (0, 0));
        // More values than there is room for between two rows take some of the rows next to them along.
        let many: List = (0..10_000).map(Value::Int).collect();
        let moved = before.clone().concat(&many).joined(&after);
        assert!((10_000..10_400).contains(&moved), "{moved}");
        let all = before.concat(&many).concat(&after);
        assert_eq!(all.len(), 60_000);
        assert!(all.iter().eq(long.iter().take(20_000).chain(many.iter()).chain(long.iter().skip(20_000))));
    }

    #[test]
    fn a_list_with_values_put_in_the_place_of_others_is_the_vector_with_them() {
        let mut numbers = numbers(3);
        let mut draw = |below: usize| usize::try_from(numbers(below as u64)).expect("a number");
        for size in [0, 1, 7, 40, 300] {
            let mut list: List = (0..size).map(Value::Int).collect();
            let mut held: Vec<Value> = list.to_vec();
            for step in 0..300 {
                let at = draw(held.len() + 1);
                let gone = draw(held.len() - at + 1).min(4);
                let came: Vec<Value> = (0..draw(4)).map(|n| Value::text(format!("{step} {n}"))).collect();
                list = list.spliced(at, gone, &came);
                held.splice(at..at + gone, came);
                assert_eq!(list.to_vec(), held, "size {size}, step {step}");
            }
            // Places past the end are its end.
            assert_eq!(list.spliced(held.len() + 5, 9, &[Value::Int(1)]).len(), held.len() + 1);
        }
    }

    // A value put between two rows of a long list is numbered between them, and the list keeps its index: a row is
    // found in it without reading the rows, as a writer that finds its row, puts a value before it, and finds the
    // next asks. Each value halves the room the two rows left, so now and then the rows next to them are numbered
    // again and the index is made again, and the list is the rows in their order all along.
    #[test]
    fn a_value_put_between_two_rows_leaves_the_list_its_index() {
        let mut list: List = (0..200).map(|n| row(n, 0)).collect();
        let mut held = list.to_vec();
        let mut kept = 0;
        for turn in 0..60 {
            assert_eq!(list.find_to_write(&Value::Int(100)).map(|slot| list.place(slot)), Some(100 + turn));
            let (at, came) = (100, row(1000 + i64::try_from(turn).unwrap(), 0));
            list = list.spliced(at, 0, std::slice::from_ref(&came));
            held.insert(at, came);
            assert_eq!(list.to_vec(), held, "turn {turn}");
            let (found, read) = list.look_for(&Value::Int(7));
            assert_eq!(found.map(|slot| list.place(slot)), Some(7));
            kept += usize::from(read == 0);
        }
        assert!(kept >= 50, "the index was kept {kept} times of 60");
        // A few values at once go between the two rows together, and one put where there is no row before is put as
        // a list before another is.
        let more = [row(2000, 0), row(2001, 0), row(2002, 0)];
        let wide = list.spliced(30, 0, &more);
        held.splice(30..30, more);
        assert_eq!((wide.to_vec(), wide.look_for(&Value::Int(2001)).1), (held.clone(), 0));
        let first = wide.spliced(0, 0, &[row(3000, 0)]);
        held.insert(0, row(3000, 0));
        assert_eq!((first.to_vec(), first.look_for(&Value::Int(3000)).1), (held, 0));
    }

    #[test]
    fn the_ends_two_runs_share_are_counted_from_the_start_first() {
        let run = |values: &[i64]| values.iter().copied().map(Value::Int).collect::<Vec<_>>();
        let same = |a: &Value, b: &Value| a == b;
        assert_eq!(shared_ends(&run(&[1, 2, 3, 4]), &run(&[1, 2, 9, 4]), same), (2, 1));
        assert_eq!(shared_ends(&run(&[1, 1]), &run(&[1]), same), (1, 0));
        assert_eq!(shared_ends(&run(&[1, 2]), &run(&[1, 2, 3]), same), (2, 0));
        assert_eq!(shared_ends(&run(&[]), &run(&[3]), same), (0, 0));
        assert_eq!(shared_ends(&run(&[5, 6]), &run(&[5, 6]), same), (2, 0));
    }

    #[test]
    fn the_rows_of_a_field_are_found_as_a_scan_finds_them_through_every_change() {
        let mut draw = numbers(7);
        // A row holds a number in the field, the nothing of an `Option`, a list, which is no key, or has no such field.
        let made = |id: i64, org: i64| {
            let held = match org {
                0..6 => Some(Value::Int(org)),
                6 => Some(Value::None),
                7 => Some(Value::List(vec![Value::Int(1)].into())),
                _ => None,
            };
            let mut fields = vec![("id".into(), Value::Int(id))];
            fields.extend(held.map(|held| ("org".into(), held)));
            Value::Rec(Rec::sorted(fields))
        };
        let mut list: List = (0..100).map(|n| made(n, n % 5)).collect();
        for step in 0..3_000 {
            // Now and then no row is one that every reader tests.
            let kinds = if step / 500 % 2 == 0 { 7 } else { 9 };
            let org = match draw(7) {
                6 => Value::None,
                org => Value::Int(i64::try_from(org).expect("a number")),
            };
            let found = list.found("org", &org);
            let loose = |row: &Value| matches!(row.field("org"), None | Some(Value::List(_)));
            let scan = list.iter().filter(|row| loose(row) || row.field("org") == Some(&org));
            assert!(found.rows.iter().eq(scan), "step {step}");
            assert_eq!(found.alike, !list.iter().any(loose), "step {step}");
            // Each in the slot it has in the list.
            let slot = |list: &List, at: usize| list.slot_at(at).and_then(|slot| list.row(slot).cloned());
            for at in 0..found.rows.len() {
                assert_eq!(slot(&found.rows, at), found.rows.slot_at(at).and_then(|slot| list.row(slot).cloned()));
            }
            // The rows that hold the key, as a list of their own and the first of them, as a scan finds them.
            let holds = |row: &&Value| row.field("org").unwrap_or(&Value::None) == &org;
            let holding: Vec<Value> = list.iter().filter(holds).cloned().collect();
            assert_eq!(list.holding("org", &org).to_vec(), holding, "step {step}");
            let first: Vec<Value> =
                list.slots_holding("org", &org, 3).into_iter().filter_map(|slot| list.row(slot).cloned()).collect();
            assert_eq!(first, holding.iter().take(3).cloned().collect::<Vec<_>>(), "step {step}");
            let at = usize::try_from(draw(u64::try_from(list.len()).expect("a length"))).expect("a place");
            let slot = list.slot_at(at).expect("a slot");
            let next =
                made(i64::try_from(draw(1000)).expect("a number"), i64::try_from(draw(kinds)).expect("a number"));
            list = match draw(3) {
                0 => list.remove(slot),
                1 => list.set(slot, next),
                _ => list.push(next),
            };
        }
    }

    #[test]
    fn the_rows_that_hold_a_value_that_shares_its_hash_or_is_a_person_s_are_told_apart() {
        use crate::value::Personal;
        let made =
            |id: i64, org: Value| Value::Rec(Rec::sorted(vec![("id".into(), Value::Int(id)), ("org".into(), org)]));
        let theirs = |org: i64| {
            Value::Personal(std::sync::Arc::new(Personal {
                subject: Value::Int(9),
                value: Value::Int(org),
                until: None,
                readers: Vec::new(),
            }))
        };
        // A person's value is under the key of what it holds, and is not the value itself.
        let mut list: List = (0..60).map(|n| made(n, Value::Int(n % 3))).collect();
        list = list.push(made(60, theirs(1)));
        let plain = |list: &List| list.iter().filter(|row| row.field("org") == Some(&Value::Int(1))).count();
        assert_eq!(list.holding("org", &Value::Int(1)).len(), plain(&list));
        assert_eq!(list.holding("org", &Value::Int(1)).len(), 20);
        // Through every change, as a scan finds them.
        let slot = list.find(&Value::Int(60)).expect("a row");
        list = list.set(slot, made(60, Value::Int(1)));
        assert_eq!(list.holding("org", &Value::Int(1)).len(), 21);
        let slot = list.find(&Value::Int(1)).expect("a row");
        list = list.set(slot, made(1, theirs(1)));
        assert_eq!(list.holding("org", &Value::Int(1)).len(), plain(&list));
        assert_eq!(list.holding("org", &Value::Int(2)).len(), 20);
        assert_eq!(list.holding("org", &Value::Int(7)).len(), 0);
    }

    #[test]
    fn a_text_and_a_number_are_two_keys() {
        let list: List = (0..50)
            .map(|n: i64| {
                let id = if n % 2 == 1 { Value::Int(n) } else { Value::text(n.to_string()) };
                Value::Rec(Rec::sorted(vec![("id".into(), id)]))
            })
            .collect();
        for _ in 0..2 {
            assert_eq!(list.find(&Value::text("7")), None);
            assert_eq!(list.find(&Value::Int(7)).map(|slot| list.place(slot)), Some(7));
            assert_eq!(list.find(&Value::text("8")).map(|slot| list.place(slot)), Some(8));
        }
    }
}
