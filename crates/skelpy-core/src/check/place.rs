//! Where each domain of a program runs (docs/design/domains.md): what the program keeps in one transaction stays
//! together, and the rows of a collection nothing joins are spread over the nodes by their `Id`.
//!
//! An effect touches one domain: one row, one row with a scalar, or what it reads whole. The names an effect touches
//! whole, its scalars and the collections it locks, and the collections of its rows, are joined into one group when
//! they are more than one; a group is one domain, placed by its name. A collection locked anywhere is one domain too. In
//! a program that keeps organisations apart, an organisation is one domain with every row of it. This says where each
//! name is, and how the domain of a call follows from its arguments; the cluster hashes a domain to a node.

use super::effects;
use super::program::{Program, RowOf};
use crate::ordered::Ordered;
use crate::syntax::ast::Place;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Where a name is: in a group, one domain; spread by row, each row placed by its `Id`; or with its organisation. A
/// replica is placed as any name, and read on every node from the copy each node keeps of the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    /// In a group, by its name.
    Group(String),
    /// Spread by row.
    Row,
    /// With its organisation.
    Org,
    /// Each row with the root of its domain, by the field that names it.
    Domain(String),
}

/// How the domain of a call follows from its arguments: a group's; the row an argument names, by its place among the
/// arguments a call gives, which secrets are not, or the caller; the organisation of the call; or none, as a call that
/// touches only rows it makes, which runs where it is called.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    /// A group's.
    Group(String),
    /// The row that the argument at this place names, itself or by a part of it.
    Row(usize, RowOf),
    /// The caller's row.
    Caller,
    /// The organisation of the call.
    Org,
    /// Where it is called.
    Here,
}

/// Where each name is, each group's names, why, how each call is routed, and what cannot be placed.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    /// Where each name is.
    pub names: Ordered<Placement>,
    /// Each group's names, sorted; a group is named by the first.
    pub groups: Ordered<Vec<String>>,
    /// Why each name is where it is, for `skelpy place`.
    pub why: Ordered<String>,
    /// How each effect's call is routed.
    pub routes: Ordered<Route>,
    /// What cannot be placed: an effect that keeps an organisation's rows with a value of the whole program.
    pub problems: Vec<String>,
}

// What an effect touches: the shared names it holds whole or by row, the collections of its rows, and its rows.
struct Touched {
    names: Vec<String>,
    rows: Vec<String>,
    identities: BTreeSet<String>,
    given: BTreeMap<String, RowOf>,
}

// The groups joined so far: each name's root, the least name of its group.
#[derive(Default)]
struct Groups(HashMap<String, String>);

impl Groups {
    fn find(&mut self, name: &str) -> String {
        let mut root = name.to_string();
        while let Some(parent) = self.0.get(&root).filter(|parent| **parent != root) {
            root.clone_from(parent);
        }
        self.0.insert(name.to_string(), root.clone());
        root
    }

    fn join(&mut self, a: &str, b: &str) {
        let (x, y) = (self.find(a), self.find(b));
        let (low, high) = if crate::text::order(&x, &y).is_le() { (x, y) } else { (y, x) };
        if low != high {
            self.0.insert(high, low);
        }
    }
}

/// The plan of a program's domains.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn plan(prog: &Program) -> Plan {
    let tenant = prog.tenant.as_ref();
    let by_org =
        |name: &str| tenant.is_some_and(|tenant| tenant.organisations.contains(name) || tenant.scoped.contains(name));
    let mut groups = Groups::default();
    let mut why: Ordered<String> = Ordered::default();
    let mut problems = Vec::new();
    let mut whole: BTreeSet<String> = BTreeSet::new();
    let mut touched: HashMap<String, Touched> = HashMap::new();
    let mut effects = effects::Touched::new(prog);
    for name in prog.effects.keys() {
        let effect = prog.effect(name).expect("an effect");
        let found = effects.of(effect);
        let mut rows: Vec<String> = Vec::new();
        for key in &found.identities {
            let collection = key.split('\0').next().unwrap_or(key).to_string();
            if !rows.contains(&collection) {
                rows.push(collection);
            }
        }
        let mut names: Vec<String> = Vec::new();
        for one in found.whole.iter().chain(&rows) {
            if prog.shared.contains(one) && !names.contains(one) {
                names.push(one.clone());
            }
        }
        for lock in &effect.locks {
            if by_org(&lock.name) {
                continue;
            }
            whole.insert(lock.name.clone());
            if !why.contains(&lock.name) {
                why.insert(lock.name.clone(), format!("effect {name} locks it"));
            }
        }
        let orgs: Vec<&String> = names.iter().filter(|one| by_org(one)).collect();
        // The rows of a domain go where their root is, and join nothing themselves.
        let others: Vec<&String> = names.iter().filter(|one| !by_org(one) && prog.domains.of(one).is_none()).collect();
        touched.insert(
            name.to_string(),
            Touched { names: names.clone(), rows, identities: found.identities.clone(), given: found.given.clone() },
        );
        if !orgs.is_empty() && !others.is_empty() {
            let list = |all: &[&String]| all.iter().map(|one| one.as_str()).collect::<Vec<_>>().join(", ");
            problems.push(format!(
                "effect {name} keeps {}, an organisation's, with {}, the whole program's, in one transaction",
                list(&orgs),
                list(&others)
            ));
            continue;
        }
        // An effect outside the organisations, or across them, reads their rows where they are: an organisation's rows
        // are on the node of its Id, so it reads none whole, and finds a row only by the Id of its organisation.
        if let (Some(place), Some(tenant)) = (effect.place, tenant) {
            let way = if place == Place::Across { "across" } else { "outside" };
            for one in found.whole.iter().filter(|one| by_org(one)) {
                problems.push(format!(
                    "effect {name} locks {one} {way} the organisations, whose rows are each on the node of its organisation, so no node holds it whole; a replica of it is read whole on every node"
                ));
            }
            for key in &found.identities {
                let (collection, token) = key.split_once('\0').unwrap_or((key, ""));
                if by_org(collection)
                    && !tenant.organisations.contains(collection)
                    && (token == "caller" || token.starts_with("param:"))
                {
                    problems.push(format!(
                        "effect {name} finds a row of {collection} by its own Id {way} the organisations, and the node of its organisation does not follow from it"
                    ));
                }
            }
        }
        if others.len() < 2 {
            continue;
        }
        for one in &others[1..] {
            groups.join(others[0], one);
        }
        for one in &others {
            if !prog.is_collection(one) {
                continue;
            }
            whole.insert((*one).clone());
            if !why.contains(one) {
                let rest: Vec<&str> = others.iter().filter(|other| *other != one).map(|other| other.as_str()).collect();
                why.insert((*one).clone(), format!("effect {name} keeps it with {}", rest.join(", ")));
            }
        }
    }
    let mut names: Ordered<Placement> = Ordered::default();
    let mut grouped: Ordered<Vec<String>> = Ordered::default();
    for name in prog.shared.keys() {
        // The rows of a domain are where its root is: with it in a group, or each on the node of its root.
        if let Some((roots, field)) = prog.domains.of(name)
            && !by_org(name)
        {
            if whole.contains(roots) {
                let group = groups.find(roots);
                names.insert(name, Placement::Group(group.clone()));
                let mut members = grouped.get(&group).cloned().unwrap_or_default();
                members.push(name.to_string());
                members.sort_by(|a, b| crate::text::order(a, b));
                grouped.insert(group, members);
                why.insert(name, format!("each row is of the domain of a row of {roots}, which is kept whole"));
            } else {
                names.insert(name, Placement::Domain(field.to_string()));
                why.insert(name, format!("each row is of the domain of a row of {roots}, and stays with it"));
            }
            continue;
        }
        if by_org(name) {
            names.insert(name, Placement::Org);
            why.insert(name, "each row is its organisation's, and stays with it".to_string());
            continue;
        }
        let collection = prog.is_collection(name);
        // A collection joined to another name is whole, so one that is not is alone.
        if collection && !whole.contains(name) {
            names.insert(name, Placement::Row);
            why.insert(name, "nothing keeps it whole, so each row is placed by its Id".to_string());
            continue;
        }
        let group = groups.find(name);
        names.insert(name, Placement::Group(group.clone()));
        let mut members = grouped.get(&group).cloned().unwrap_or_default();
        members.push(name.to_string());
        members.sort_by(|a, b| crate::text::order(a, b));
        grouped.insert(group, members);
        if !why.contains(name) {
            why.insert(
                name,
                if collection { "kept whole" } else { "a value of the whole program, one domain" }.to_string(),
            );
        }
    }
    let mut routes: Ordered<Route> = Ordered::default();
    for name in prog.effects.keys() {
        let effect = prog.effect(name).expect("an effect");
        let Touched { names: held, rows, identities, given } = &touched[name];
        if let Some(Placement::Group(group)) =
            held.iter().filter_map(|one| names.get(one)).find(|place| matches!(place, Placement::Group(_)))
        {
            routes.insert(name, Route::Group(group.clone()));
            continue;
        }
        // Inside an organisation, a call runs on its node, one that touches none of its rows too, since the members,
        // who may call it, are there. Outside the organisations, or across them, it runs on the node of the
        // organisation an argument names, or where it is called when it makes the organisation it touches.
        if effect.place.is_none() && tenant.is_some() {
            routes.insert(name, Route::Org);
            continue;
        }
        let key = identities.iter().find(|key| rows.iter().any(|one| key.split('\0').next() == Some(one.as_str())));
        let route = match key.and_then(|key| given.get(key)) {
            Some(row) if row.param == "caller" => Route::Caller,
            // The place of the parameter among the arguments a call gives, which a secret is not one of.
            Some(row) => match effect.params.iter().filter(|one| !one.secret).position(|one| one.name == row.param) {
                Some(at) => Route::Row(at, row.clone()),
                None => Route::Here,
            },
            None => Route::Here,
        };
        routes.insert(name, route);
    }
    Plan { names, groups: grouped, why, routes, problems }
}

/// The plan as `skelpy place` prints it, with the node of each group when the nodes are given.
#[must_use]
pub fn place_text(prog: &Program, plan: &Plan, node_of_group: Option<&dyn Fn(&str) -> String>) -> String {
    let mut lines = Vec::new();
    let mut sorted: Vec<(&str, &Placement)> = plan.names.iter().collect();
    sorted.sort_by(|a, b| crate::text::order(a.0, b.0));
    for (name, place) in sorted {
        let at = match place {
            Placement::Group(group) => format!(
                "group {group}{}",
                node_of_group.map(|node| format!(", on {}", node(group))).unwrap_or_default()
            ),
            Placement::Row => "spread by row".into(),
            Placement::Org => "with its organisation".into(),
            Placement::Domain(field) => format!("with the root its {field} names"),
        };
        let copy = prog
            .shared_of(name)
            .and_then(|shared| shared.replica_of.as_ref())
            .map(|of| format!("; a copy of {of}, read on every node"))
            .unwrap_or_default();
        lines.push(format!("{name}: {at}; {}{copy}", plan.why.get(name).map_or("", String::as_str)));
    }
    for problem in &plan.problems {
        lines.push(format!("cannot be placed: {problem}"));
    }
    lines.join("\n")
}
