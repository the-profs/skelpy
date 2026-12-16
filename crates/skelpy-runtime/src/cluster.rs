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
