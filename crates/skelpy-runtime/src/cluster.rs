//! The nodes of a cluster (docs/design/domains.md): each domain of a program, a group of what stays together or a row
//! of a collection spread by its `Id`, is held by one node, the one its name scores highest with, so every node finds
//! the same node for a domain without asking, and a node that joins or leaves moves only the domains it wins or held.
//!
//! A domain and a node are each a number of 64 bits, and the score of a node with a domain is the two, one against the
//! other bit by bit, stirred (docs/spec/protocols.md): finding the node of a domain costs a few steps for each node,
//! and nothing is hashed for a row, whose number its `Id` gives.

use skelpy_core::value::Value;

/// A node: its name, and where it is reached, when that is said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Its name: letters, digits, and `-`.
    pub name: String,
    /// Its address, empty when not said.
    pub url: String,
}

/// Whether a text may name a node: letters, digits, and `-`, so it names a folder too, on every system.
#[must_use]
pub fn is_node_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// The nodes a list names, `a,b=http://b:4173,c`.
///
/// # Errors
/// A name of other letters, a name listed twice, or a list of none.
pub fn parse_nodes(text: &str) -> Result<Vec<Node>, String> {
    let mut nodes: Vec<Node> = Vec::new();
    for part in text.split(',').map(str::trim).filter(|part| !part.is_empty()) {
        let (name, url) = part.split_once('=').unwrap_or((part, ""));
        if !is_node_name(name) {
            return Err(format!("{name} is not the name of a node: letters, digits, and - only"));
        }
        if nodes.iter().any(|node| node.name == name) {
            return Err(format!("node {name} is listed twice"));
        }
        nodes.push(Node { name: name.to_string(), url: url.to_string() });
    }
    if nodes.is_empty() {
        return Err("the list of nodes is empty".into());
    }
    Ok(nodes)
}

/// A domain, as the number that places it on a node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Domain(u64);

// The number of a text said in parts: FNV-1a of 64 bits over their bytes, one part after another.
fn number(parts: &[&str]) -> u64 {
    let bytes = parts.iter().flat_map(|part| part.bytes());
    bytes.fold(0xCBF2_9CE4_8422_2325, |hash: u64, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01B3))
}

// A number stirred, so that two that differ in one bit give two that differ in about half of theirs: the last step of
// SplitMix64, which gives each number another and no two the same.
const fn stir(mut x: u64) -> u64 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

// The number of a node: of its name, stirred.
fn mark(node: &str) -> u64 {
    stir(number(&[node]))
}

// How a node scores with a domain.
const fn score(mark: u64, domain: Domain) -> u64 {
    stir(mark ^ domain.0)
}

// The place in a list of the node that holds a domain, by the numbers of the nodes: the one that scores highest with
// it, the first by name of two that score the same.
fn highest(nodes: &[String], marks: &[u64], domain: Domain) -> usize {
    let mut best = 0;
    let mut top = 0;
    for (at, mark) in marks.iter().enumerate() {
        let value = score(*mark, domain);
        if at == 0 || value > top || (value == top && nodes[at] < nodes[best]) {
            best = at;
            top = value;
        }
    }
    best
}

/// The node that holds a domain: the one that scores highest with it, the first by name of two that score the same.
#[must_use]
pub fn node_of(nodes: &[String], domain: Domain) -> &str {
    let marks: Vec<u64> = nodes.iter().map(|node| mark(node)).collect();
    nodes.get(highest(nodes, &marks, domain)).map_or("", String::as_str)
}

/// The domain of a row, by its `Id`: the rows of every collection spread by row with one `Id` are one place. Its
/// number is the two halves of the `Id`, one against the other bit by bit.
#[must_use]
pub fn row_domain(id: &Value) -> Domain {
    let Value::Id(bytes) = id else { return Domain(number(&["row:", &id.key()])) };
    let (first, second) = bytes.split_at(8);
    let half = |bytes: &[u8]| bytes.iter().fold(0u64, |half, byte| (half << 8) | u64::from(*byte));
    Domain(half(first) ^ half(second))
}

/// The domain of a group of what stays together.
#[must_use]
pub fn group_domain(name: &str) -> Domain {
    Domain(number(&["group:", name]))
}

/// The domain of a device's account, or of a code of `/account`, by the hash of its token or code.
#[must_use]
pub fn account_domain(key: &str) -> Domain {
    Domain(number(&["account:", key]))
}

/// The domain of what is counted of an address, wherever it comes to.
#[must_use]
pub fn address_domain(address: &str) -> Domain {
    Domain(number(&["address:", address]))
}

/// What a node of a cluster knows: its name, the names of all, and where the program's domains are.
#[derive(Debug)]
pub struct Placed {
    /// The names of the nodes.
    pub names: Vec<String>,
    /// This node's name.
    pub own: String,
    // The number of each node, and the place of this one among them.
    marks: Vec<u64>,
    at: usize,
    plan: skelpy_core::check::place::Plan,
}

impl Placed {
    /// A node of a cluster, for a program that can be placed on many nodes.
    ///
    /// # Errors
    /// A node not in the list, or a program that cannot be placed, with why.
    pub fn new(prog: &skelpy_core::check::program::Program, own: &str, names: &[String]) -> Result<Placed, String> {
        let Some(at) = names.iter().position(|name| name == own) else {
            return Err(format!("node {own} is not in the list of nodes"));
        };
        let plan = skelpy_core::check::place::plan(prog);
        if !plan.problems.is_empty() {
            return Err(format!("the program cannot be placed on many nodes: {}", plan.problems.join("; ")));
        }
        let marks = names.iter().map(|name| mark(name)).collect();
        Ok(Placed { names: names.to_vec(), own: own.to_string(), marks, at, plan })
    }

    /// Where a name is.
    #[must_use]
    pub fn placement(&self, name: &str) -> Option<&skelpy_core::check::place::Placement> {
        self.plan.names.get(name)
    }

    /// The node a domain is on.
    #[must_use]
    pub fn node_of(&self, domain: Domain) -> &str {
        &self.names[highest(&self.names, &self.marks, domain)]
    }

    /// The domain a call of an effect touches, from its arguments: none when it touches only rows it makes, and runs
    /// where it is called.
    #[must_use]
    pub fn domain_of(&self, effect: &str, args: &[Value], caller: &Value, tenant: Option<&Value>) -> Option<Domain> {
        use skelpy_core::check::place::Route;
        match self.plan.routes.get(effect)? {
            Route::Group(name) => Some(group_domain(name)),
            Route::Row(at, row) => args.get(*at).and_then(|given| row.within(given)).map(row_domain),
            Route::Caller => Some(row_domain(caller)),
            // An organisation is on the node its Id falls on, where the call that made it ran.
            Route::Org => tenant.map(row_domain),
            Route::Here => None,
        }
    }

    /// The node a call of an effect runs on: its domain's, or this one when it touches only rows it makes.
    #[must_use]
    pub fn node_of_call(&self, effect: &str, args: &[Value], caller: &Value, tenant: Option<&Value>) -> &str {
        match self.domain_of(effect, args, caller, tenant) {
            Some(domain) => self.node_of(domain),
            None => &self.own,
        }
    }

    /// The node of a message: of one a node does, a forget or a sign-out, that node; a write to a database, this one; any other, its
    /// effect's, which the clock calls.
    #[must_use]
    pub fn node_of_job(&self, job: &skelpy_core::log::event::Crossing, clock: &Value) -> String {
        if job.for_node() {
            return job.node.clone().unwrap_or_else(|| self.own.clone());
        }
        if job.exec.is_some() {
            return self.own.clone();
        }
        self.node_of_call(&job.name, &job.args, clock, job.tenant.as_ref()).to_string()
    }

    /// Whether this node holds a name: one spread by row, by organisation, or by domain, or a group on this node.
    #[must_use]
    pub fn holds_name(&self, name: &str) -> bool {
        use skelpy_core::check::place::Placement;
        match self.placement(name) {
            Some(Placement::Row | Placement::Org | Placement::Domain(_)) => true,
            Some(Placement::Group(group)) => self.node_of(group_domain(group)) == self.own,
            None => false,
        }
    }

    /// Whether an `Id` falls on this node, so a row made with it is made where it stays: whether no other node scores
    /// higher with it, which the first that does settles.
    #[must_use]
    pub fn holds(&self, id: &Value) -> bool {
        let domain = row_domain(id);
        let own = score(self.marks[self.at], domain);
        self.marks.iter().enumerate().all(|(at, mark)| {
            let other = score(*mark, domain);
            at == self.at || other < own || (other == own && self.own < self.names[at])
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nodes(count: usize) -> Vec<String> {
        (1..=count).map(|n| format!("core-{n}")).collect()
    }

    // The rows a list of nodes spreads, by the place of the node of each: identities of a seed, and identities that
    // differ in their last bits only, as numbers counted up do.
    fn spread(nodes: &[String]) -> Vec<usize> {
        let seeded = (0..20_000).map(|n| Value::seeded_id(7, n));
        let counted = (0..20_000u64).map(|n| {
            let mut bytes = [0u8; 16];
            bytes[8..].copy_from_slice(&n.to_be_bytes());
            Value::Id(bytes)
        });
        let mut rows = vec![0; nodes.len()];
        for id in seeded.chain(counted) {
            let node = node_of(nodes, row_domain(&id));
            rows[nodes.iter().position(|name| name == node).expect("a node of the list")] += 1;
        }
        rows
    }

    #[test]
    fn rows_are_spread_evenly_over_the_nodes() {
        for count in [2, 3, 4, 7, 16, 64] {
            let rows = spread(&nodes(count));
            let even = 40_000 / count;
            assert!(
                rows.iter().all(|held| held * 5 > even * 4 && held * 5 < even * 6),
                "{count} nodes hold {rows:?} rows, a fifth off {even} or more"
            );
        }
    }

    #[test]
    fn a_node_added_takes_only_the_rows_it_wins() {
        let (before, after) = (nodes(4), nodes(5));
        for n in 0..5_000 {
            let domain = row_domain(&Value::seeded_id(3, n));
            let (was, now) = (node_of(&before, domain), node_of(&after, domain));
            assert!(was == now || now == "core-5", "a row of {was} went to {now}");
        }
    }

    #[test]
    fn a_node_finds_the_same_node_as_the_list_does() {
        let names = nodes(5);
        let source = "shared seats: Int = 0";
        let items = skelpy_core::syntax::parser::parse(source, None).expect("it parses");
        let prog = skelpy_core::check::compile::compile(items).expect("it compiles");
        for own in &names {
            let placed = Placed::new(&prog, own, &names).expect("placed");
            for n in 0..2_000 {
                let id = Value::seeded_id(11, n);
                let node = node_of(&names, row_domain(&id));
                assert_eq!(placed.node_of(row_domain(&id)), node);
                assert_eq!(placed.holds(&id), node == own);
            }
            for group in ["seats", "opened", "every:tick"] {
                assert_eq!(placed.node_of(group_domain(group)), node_of(&names, group_domain(group)));
            }
        }
    }

    #[test]
    fn groups_and_accounts_are_spread_too() {
        let names = nodes(4);
        let mut held = vec![0; names.len()];
        for n in 0..4_000 {
            let domain = if n % 2 == 0 { group_domain(&format!("g{n}")) } else { account_domain(&format!("{n:064x}")) };
            let node = node_of(&names, domain);
            held[names.iter().position(|name| name == node).expect("a node of the list")] += 1;
        }
        assert!(held.iter().all(|held| (800..1200).contains(held)), "{held:?}");
    }
}
