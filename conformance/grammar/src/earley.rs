//! Whether the grammar takes a text: Earley's recognizer, over the characters, of the rules the grammar is made into.
//! It reads the grammar as the published GBNF does, a character at a time, so what it takes is what a decoder held by
//! that grammar may write.

use foldhash::{HashMap, HashSet};

use crate::core::{Core, Node, effective};
use crate::read::{Op, Ranges};

struct Terminal {
    ascii: [bool; 128],
    ranges: Ranges,
}

/// The recognizer of a grammar: its rules as productions of symbols, a terminal a negative one, written one after
/// another in one array, each ended by the rule it is of; an item is a place in that array.
pub struct Recognizer {
    ids: HashMap<String, i32>,
    code: Vec<i32>,
    starts: Vec<Vec<u32>>,
    terminals: Vec<Terminal>,
    nullable: Vec<bool>,
}

// The end of a production of a rule is written `END - rule`, below every terminal.
const END: i32 = -(1 << 30);

// The productions of a grammar as they are made.
struct Productions {
    ids: HashMap<String, i32>,
    lhs: Vec<i32>,
    rhs: Vec<Vec<i32>>,
    by_lhs: Vec<Vec<usize>>,
    terminals: Vec<Terminal>,
    terminal_keys: HashMap<Ranges, i32>,
}

/// How far the grammar reads a text: the whole of it, or the character where it stops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Read {
    /// It takes the whole text.
    Takes,
    /// It stops at this character, counted in code points.
    Stops(usize),
}

impl Read {
    /// Whether the grammar takes the whole text.
    #[must_use]
    pub fn ok(self) -> bool {
        self == Read::Takes
    }
}

impl Recognizer {
    /// The recognizer of a grammar.
    ///
    /// # Panics
    /// When a rule names one the grammar does not have.
    #[must_use]
    pub fn new(core: &Core) -> Recognizer {
        Productions::of(core).recognizer()
    }
}

impl Productions {
    fn of(core: &Core) -> Productions {
        let mut productions = Productions {
            ids: HashMap::default(),
            lhs: Vec::new(),
            rhs: Vec::new(),
            by_lhs: Vec::new(),
            terminals: Vec::new(),
            terminal_keys: HashMap::default(),
        };
        for name in core.rules.keys() {
            productions.symbol(name);
        }
        for (name, node) in &core.rules {
            let id = productions.ids[name];
            productions.alternatives(id, node);
        }
        productions
    }

    // The productions written one after another, each ended by its rule.
    fn recognizer(self) -> Recognizer {
        let nullable = self.nullable();
        let mut code = Vec::new();
        let mut starts = vec![Vec::new(); self.by_lhs.len()];
        for (lhs, rhs) in self.lhs.iter().zip(&self.rhs) {
            starts[usize::try_from(*lhs).expect("a rule")].push(u32::try_from(code.len()).expect("a place"));
            code.extend_from_slice(rhs);
            code.push(END - lhs);
        }
        Recognizer { ids: self.ids, code, starts, terminals: self.terminals, nullable }
    }

    fn symbol(&mut self, name: &str) -> i32 {
        if let Some(&id) = self.ids.get(name) {
            return id;
        }
        let id = self.fresh();
        self.ids.insert(name.to_string(), id);
        id
    }

    fn fresh(&mut self) -> i32 {
        self.by_lhs.push(Vec::new());
        i32::try_from(self.by_lhs.len() - 1).expect("a symbol")
    }

    fn production(&mut self, lhs: i32, rhs: Vec<i32>) {
        self.by_lhs[usize::try_from(lhs).expect("a rule")].push(self.lhs.len());
        self.lhs.push(lhs);
        self.rhs.push(rhs);
    }

    fn alternatives(&mut self, lhs: i32, node: &Node) {
        if let Node::Alt(items) = node {
            for item in items {
                let rhs = self.sequence(item);
                self.production(lhs, rhs);
            }
        } else {
            let rhs = self.sequence(node);
            self.production(lhs, rhs);
        }
    }

    // The symbols of a part, with a text as its characters and a sequence as its parts.
    fn sequence(&mut self, node: &Node) -> Vec<i32> {
        match node {
            Node::Lit(s) => s.chars().map(|ch| self.terminal(&[(u32::from(ch), u32::from(ch))], false)).collect(),
            Node::Seq(items) => items.iter().flat_map(|item| self.sequence(item)).collect(),
            Node::Empty => Vec::new(),
            _ => vec![self.one(node)],
        }
    }

    fn one(&mut self, node: &Node) -> i32 {
        match node {
            Node::Ref(name) => *self.ids.get(name).unwrap_or_else(|| panic!("no rule {name}")),
            Node::Class { ranges, negated } => self.terminal(ranges, *negated),
            Node::Alt(_) => {
                let id = self.fresh();
                self.alternatives(id, node);
                id
            }
            Node::Rep { op, item } => {
                let id = self.fresh();
                let item = self.sequence(item);
                // Repeated from the left, which Earley reads in a time that grows with the text, not its square.
                if *op == Op::Maybe {
                    self.production(id, Vec::new());
                    self.production(id, item);
                } else {
                    self.production(id, if *op == Op::Any { Vec::new() } else { item.clone() });
                    let mut again = vec![id];
                    again.extend(item);
                    self.production(id, again);
                }
                id
            }
            _ => {
                let id = self.fresh();
                let rhs = self.sequence(node);
                self.production(id, rhs);
                id
            }
        }
    }

    fn terminal(&mut self, ranges: &[(u32, u32)], negated: bool) -> i32 {
        let set = effective(ranges, negated);
        if let Some(&t) = self.terminal_keys.get(&set) {
            return t;
        }
        let mut ascii = [false; 128];
        for &(a, b) in &set {
            for cp in a..=b.min(127) {
                ascii[cp as usize] = true;
            }
        }
        let t = -1 - i32::try_from(self.terminals.len()).expect("a terminal");
        self.terminal_keys.insert(set.clone(), t);
        self.terminals.push(Terminal { ascii, ranges: set });
        t
    }

    fn nullable(&self) -> Vec<bool> {
        let mut nullable = vec![false; self.by_lhs.len()];
        let mut changed = true;
        while changed {
            changed = false;
            for p in 0..self.lhs.len() {
                let lhs = usize::try_from(self.lhs[p]).expect("a rule");
                if nullable[lhs] {
                    continue;
                }
                if self.rhs[p].iter().all(|&s| s >= 0 && nullable[usize::try_from(s).expect("a rule")]) {
                    nullable[lhs] = true;
                    changed = true;
                }
            }
        }
        nullable
    }
}

impl Recognizer {
    fn matches(&self, t: i32, cp: u32) -> bool {
        let terminal = &self.terminals[usize::try_from(-1 - t).expect("a terminal")];
        if cp < 128 {
            return terminal.ascii[cp as usize];
        }
        terminal.ranges.iter().any(|&(a, b)| a <= cp && cp <= b)
    }

    /// How far the grammar reads `text` from the rule `entry`.
    ///
    /// # Panics
    /// When the grammar has no rule `entry`.
    #[must_use]
    pub fn read(&self, entry: &str, text: &str) -> Read {
        let rule = *self.ids.get(entry).unwrap_or_else(|| panic!("no rule {entry}"));
        let start = usize::try_from(rule).expect("a rule");
        let chars: Vec<u32> = text.chars().map(u32::from).collect();
        let n = chars.len();
        if n == 0 {
            return if self.nullable[start] { Read::Takes } else { Read::Stops(0) };
        }
        // Each column holds its items, each a place in a production and where it started, and those of them that wait
        // for a rule, by the rule, once it is read.
        let mut columns: Vec<Column> = vec![Column::default()];
        columns[0].items.extend(self.starts[start].iter().map(|&p| (p, 0)));
        // The items of the column being read, and of the next, each kept once.
        let mut seen = Seen::default();
        let mut seen_next = Seen::default();
        let mut predicted = vec![usize::MAX; self.starts.len()];
        predicted[start] = 0;
        let mut taken = false;
        let mut last = 0;
        for i in 0..=n {
            if columns[i].items.is_empty() {
                break;
            }
            last = i;
            let here = u32::try_from(i).expect("a place");
            let (done, rest) = columns.split_at_mut(i);
            let column = &mut rest[0];
            let mut scanning = Vec::new();
            let mut k = 0;
            while k < column.items.len() {
                let (pos, origin) = column.items[k];
                k += 1;
                let next = self.code[pos as usize];
                if next <= END {
                    // An item complete where it started was given its rule as nothing when it was predicted.
                    if origin == here {
                        continue;
                    }
                    let lhs = END - next;
                    if i == n && origin == 0 && lhs == rule {
                        taken = true;
                    }
                    let from = &done[origin as usize];
                    let at = from.waiting.partition_point(|&(symbol, _)| symbol < lhs);
                    for &(_, w) in from.waiting[at..].iter().take_while(|&&(symbol, _)| symbol == lhs) {
                        let (p, o) = from.items[w as usize];
                        seen.add(&mut column.items, p + 1, o);
                    }
                    continue;
                }
                if next < 0 {
                    scanning.push(pos);
                    scanning.push(origin);
                    continue;
                }
                column.waiting.push((next, u32::try_from(k - 1).expect("an item")));
                let symbol = usize::try_from(next).expect("a rule");
                if predicted[symbol] != i {
                    predicted[symbol] = i;
                    // An item at the start of its production is made only here, once for each rule in a column.
                    column.items.extend(self.starts[symbol].iter().map(|&p| (p, here)));
                }
                if self.nullable[symbol] {
                    seen.add(&mut column.items, pos + 1, origin);
                }
            }
            column.waiting.sort_by_key(|&(symbol, _)| symbol);
            if i == n {
                break;
            }
            let cp = chars[i];
            let mut following = Column::default();
            for pair in scanning.chunks_exact(2) {
                if self.matches(self.code[pair[0] as usize], cp) {
                    seen_next.add(&mut following.items, pair[0] + 1, pair[1]);
                }
            }
            columns.push(following);
            std::mem::swap(&mut seen, &mut seen_next);
            seen_next.clear();
        }
        if taken { Read::Takes } else { Read::Stops(last) }
    }
}

// The items of one place in the text, and those that wait for a rule, by it.
#[derive(Default)]
struct Column {
    items: Vec<(u32, u32)>,
    waiting: Vec<(i32, u32)>,
}

// The items of a column, each kept once.
#[derive(Default)]
struct Seen(HashSet<u64>);

impl Seen {
    fn add(&mut self, items: &mut Vec<(u32, u32)>, pos: u32, origin: u32) {
        if self.0.insert(u64::from(pos) << 32 | u64::from(origin)) {
            items.push((pos, origin));
        }
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}
