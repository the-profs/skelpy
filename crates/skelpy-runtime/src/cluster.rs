//! The nodes of a cluster (docs/design/domains.md): each domain of a program, a group of what stays together or a row
//! of a collection spread by its `Id`, is held by one node, the one its name scores highest with, so every node finds
//! the same node for a domain without asking, and a node that joins or leaves moves only the domains it wins or held.

use skelpy_core::hash::Sha256;
use skelpy_core::value::Value;

/// A node: its name, and where it is reached, when that is said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// Its name: letters, digits, and `-`.
    pub name: String,
    /// Its address, empty when not said.
    pub url: String,
}

/// The nodes a list names, `a,b=http://b:4173,c`.
///
/// # Errors
/// A name of other letters, a name listed twice, or a list of none.
pub fn parse_nodes(text: &str) -> Result<Vec<Node>, String> {
    let mut nodes: Vec<Node> = Vec::new();
    for part in text.split(',').map(str::trim).filter(|part| !part.is_empty()) {
        let (name, url) = part.split_once('=').unwrap_or((part, ""));
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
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

// How a node scores with a domain: the first eight bytes of the SHA-256 of the node, a zero, and the domain.
fn score(node: &str, domain: &str) -> u64 {
    let mut hash = Sha256::new();
    hash.update(node);
    hash.update([0]);
    hash.update(domain);
    let digest = hash.finish();
    u64::from_be_bytes([digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]])
}

/// The node that holds a domain: the one that scores highest with it, the first by name of two that score the same.
#[must_use]
pub fn node_of<'n>(nodes: &'n [String], domain: &str) -> &'n str {
    let mut best: &str = nodes.first().map_or("", String::as_str);
    let mut top: Option<u64> = None;
    for node in nodes {
        let value = score(node, domain);
        if top.is_none_or(|top| value > top || (value == top && node.as_str() < best)) {
            best = node;
            top = Some(value);
        }
    }
    best
}

/// The domain of a row, by its `Id`: the rows of every collection spread by row with one `Id` are one place.
#[must_use]
pub fn row_domain(id: &Value) -> String {
    format!("row:{}", id.key())
}

/// The domain of a group of what stays together.
#[must_use]
pub fn group_domain(name: &str) -> String {
    format!("group:{name}")
}

/// What a node of a cluster knows: its name, the names of all, and where the program's domains are.
#[derive(Debug)]
pub struct Placed {
    /// The names of the nodes.
    pub names: Vec<String>,
    /// This node's name.
    pub own: String,
    plan: skelpy_core::check::place::Plan,
}

impl Placed {
    /// A node of a cluster, for a program that can be placed on many nodes.
    ///
    /// # Errors
    /// A node not in the list, or a program that cannot be placed, with why.
    pub fn new(prog: &skelpy_core::check::program::Program, own: &str, names: &[String]) -> Result<Placed, String> {
        if !names.iter().any(|name| name == own) {
            return Err(format!("node {own} is not in the list of nodes"));
        }
        let plan = skelpy_core::check::place::plan(prog);
        if !plan.problems.is_empty() {
            return Err(format!("the program cannot be placed on many nodes: {}", plan.problems.join("; ")));
        }
        Ok(Placed { names: names.to_vec(), own: own.to_string(), plan })
    }

    /// Where a name is.
    #[must_use]
    pub fn placement(&self, name: &str) -> Option<&skelpy_core::check::place::Placement> {
        self.plan.names.get(name)
    }

    /// The node a domain is on.
    #[must_use]
    pub fn node_of(&self, domain: &str) -> &str {
        node_of(&self.names, domain)
    }

    /// The domain a call of an effect touches, from its arguments: none when it touches only rows it makes, and runs
    /// where it is called.
    #[must_use]
    pub fn domain_of(&self, effect: &str, args: &[Value], caller: &Value, tenant: Option<&Value>) -> Option<String> {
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
            Some(domain) => node_of(&self.names, &domain),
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
            Some(Placement::Group(group)) => self.node_of(&group_domain(group)) == self.own,
            None => false,
        }
    }

    /// Whether an `Id` falls on this node, so a row made with it is made where it stays.
    #[must_use]
    pub fn holds(&self, id: &Value) -> bool {
        node_of(&self.names, &row_domain(id)) == self.own
    }
}
