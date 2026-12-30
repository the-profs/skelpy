//! The nodes of a cluster a server hosts: what its environment says of them, held to the folder its logs are in, which
//! says what wrote them. A row does not move from a node to another, so a server goes on with the nodes its logs were
//! written by ([design](../../../docs/design/domains.md#the-cores-of-a-server)).

use skelpy_core::bounds::CORES_MOST;
use skelpy_runtime::cluster::{Node, Placed, is_node_name, parse_nodes};
use skelpy_runtime::disk;
use skelpy_runtime::log::restore::{Keep, Ready, Replaced, kept_beside, ready};
use skelpy_runtime::log::store;
use std::path::{Path, PathBuf};

/// The file, in the folder where a server alone on several cores keeps its logs, that says how many cores wrote them.
const CORES: &str = "cores";

/// The cluster a server is of: the nodes of the list it hosts, the list, and the key the requests between servers are
/// signed with, which a server that hosts every node has none of.
#[derive(Clone)]
pub struct Cluster {
    pub(crate) hosted: Vec<String>,
    pub(crate) nodes: Vec<Node>,
    pub(crate) key: String,
    /// The authorities the nodes' certificates are held to beside the system's, `SKELPY_CLUSTER_CA`.
    pub(crate) authorities: Vec<rustls::pki_types::CertificateDer<'static>>,
}

impl std::fmt::Debug for Cluster {
    // The key is not said.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cluster").field("hosted", &self.hosted).field("nodes", &self.nodes).finish_non_exhaustive()
    }
}

// What the environment says of the cluster: nothing, on how many cores a server alone runs, or the nodes of many
// servers and those this one hosts.
enum Said {
    Nothing,
    Cores(usize),
    Nodes(Cluster),
}

impl Cluster {
    /// The cluster a server that keeps no log is of, as `var` reads it: none when nothing says one. `SKELPY_CORES`
    /// makes a server alone the cluster of that many nodes, `core-1` and on, all hosted by it; `SKELPY_NODES`,
    /// `SKELPY_NODE`, and `SKELPY_CLUSTER_KEY` make it a server of a cluster of many, which hosts the nodes
    /// `SKELPY_NODE` names, one or several with a comma between. A node's address is https, but on this machine; the
    /// key is long enough not to be guessed. The nodes' certificates are held to the authorities the system trusts,
    /// and to those in the file `SKELPY_CLUSTER_CA` names, for a cluster with an authority of its own.
    ///
    /// # Errors
    /// A count of cores that is not one, or given with a list; a list that is not one, a node this server hosts that is
    /// not in it, a key too short, an address in clear to another machine, or authorities that cannot be read.
    pub fn of_env(var: impl Fn(&str) -> Option<String>) -> Result<Option<Cluster>, String> {
        Ok(match Self::said(var)? {
            Said::Nothing | Said::Cores(1) => None,
            Said::Cores(count) => Some(Cluster::of_cores(count)),
            Said::Nodes(cluster) => Some(cluster),
        })
    }

    /// The cluster of a server that keeps its log in a folder, as `var` reads it and the folder allows it. A server
    /// alone goes on on as many cores as its logs were written on, which the folder says and `SKELPY_CORES` need not
    /// say again; and the logs the folder holds are those of the nodes the server hosts, so none is left unread.
    /// Nothing is written: what opens the logs to write them says the cores in the folder first, with `keep`.
    ///
    /// # Errors
    /// What `of_env` refuses; another count of cores than the logs were written on, or a list of nodes on such logs; a
    /// folder that holds the log of a node the server does not host; or one that cannot be read.
    pub fn of_log(var: impl Fn(&str) -> Option<String>, log: &Path) -> Result<Option<Cluster>, String> {
        let shown = log.display();
        let moves = "a row does not move from a core to another";
        let cluster = match (Self::said(var)?, written_on(log)?) {
            (Said::Nodes(_), Some(written)) => {
                return Err(format!(
                    "{shown} was written by a server alone on {written} cores, and SKELPY_NODES makes this one a server of many: {moves}, nor to another server"
                ));
            }
            (Said::Cores(count), Some(written)) if count != written => {
                return Err(format!(
                    "{shown} was written on {written} cores, and SKELPY_CORES says {count}: {moves}, so the server runs on as many as wrote its log"
                ));
            }
            (Said::Cores(_) | Said::Nothing, Some(written)) => Some(Cluster::of_cores(written)),
            (Said::Cores(count), None) if count > 1 => {
                if store::holds(log) {
                    return Err(format!(
                        "{shown} was written on one core, and SKELPY_CORES says {count}: {moves}, so the server runs on as many as wrote its log"
                    ));
                }
                Some(Cluster::of_cores(count))
            }
            (Said::Cores(_) | Said::Nothing, None) => None,
            (Said::Nodes(cluster), None) => Some(cluster),
        };
        // A log of the folder that the server does not open would be left unread, and what it holds would seem lost.
        let hosted = cluster.as_ref().map(Cluster::hosted).unwrap_or_default();
        let several = hosted.len() > 1;
        let inside = logs_inside(log);
        let unread: Vec<&str> =
            inside.iter().filter(|name| !several || !hosted.contains(name)).map(String::as_str).collect();
        let names = |names: &[&str]| names.join(", ");
        if several && store::holds(log) {
            return Err(format!(
                "{shown} holds the log of a server of one node, and this one hosts {}: each keeps its log in a folder of its name there, and a log does not move",
                hosted.join(", ")
            ));
        }
        if !unread.is_empty() {
            let does = match hosted {
                [] => "is no node of a cluster".to_string(),
                [one] => format!("hosts {one} alone"),
                several => format!("hosts {}", several.join(", ")),
            };
            return Err(format!(
                "{shown} holds the logs of the nodes {}, and this server {does}: start it with the nodes its logs were written by",
                names(&unread)
            ));
        }
        Ok(cluster)
    }

    // What the environment says.
    fn said(var: impl Fn(&str) -> Option<String>) -> Result<Said, String> {
        let given = |name: &str| var(name).map(|said| said.trim().to_string()).filter(|said| !said.is_empty());
        let list = given("SKELPY_NODES");
        if let Some(cores) = given("SKELPY_CORES") {
            if list.is_some() {
                return Err(
                    "SKELPY_CORES is of a server alone: in a cluster each core is a node of SKELPY_NODES, and SKELPY_NODE names the nodes this server hosts, with a comma between"
                        .into(),
                );
            }
            let Some(count) = cores.parse::<usize>().ok().filter(|count| (1..=CORES_MOST).contains(count)) else {
                return Err(format!(
                    "SKELPY_CORES is how many cores the server runs its domains on, 1 to {CORES_MOST}, and {cores} is not"
                ));
            };
            return Ok(Said::Cores(count));
        }
        let Some(list) = list else { return Ok(Said::Nothing) };
        let nodes = parse_nodes(&list)?;
        let said = given("SKELPY_NODE").unwrap_or_default();
        let hosted: Vec<String> = said.split(',').map(|name| name.trim().to_string()).collect();
        let known = |name: &String| nodes.iter().any(|node| node.name == *name);
        let twice = hosted.iter().enumerate().any(|(at, name)| hosted[..at].contains(name));
        if !hosted.iter().all(known) || twice {
            let names: Vec<&str> = nodes.iter().map(|node| node.name.as_str()).collect();
            return Err(format!(
                "SKELPY_NODE names the node this server is, or those it hosts with a comma between, each once, of {}",
                names.join(", ")
            ));
        }
        // The log of a node hosted with others is in a folder of its name, among what a log keeps in its own.
        let taken = |name: &&String| store::NAMES.contains(&name.as_str()) || name.as_str() == CORES;
        if let Some(name) = hosted.iter().find(taken).filter(|_| hosted.len() > 1) {
            return Err(format!(
                "node {name} is not hosted with others: a server that hosts several nodes keeps the log of each in a folder of its name, and a log keeps something of its own under {name}; give the node another name, or a server of its own"
            ));
        }
        let key = var("SKELPY_CLUSTER_KEY").unwrap_or_default();
        if key.chars().count() < 32 {
            return Err(
                "SKELPY_CLUSTER_KEY is the key the nodes sign their messages with, at least 32 characters".into()
            );
        }
        for node in &nodes {
            let Some((scheme, host)) = address_of(&node.url) else {
                return Err(format!("node {} has no address: {}=https://host:port", node.name, node.name));
            };
            let local = matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]");
            if scheme != "https" && !local {
                return Err(format!(
                    "node {} is reached over {scheme}:, and a message between nodes carries people's values: https only, but on this machine",
                    node.name
                ));
            }
        }
        let authorities =
            match var("SKELPY_CLUSTER_CA").map(|path| path.trim().to_string()).filter(|path| !path.is_empty()) {
                Some(path) => crate::tls::authorities(&path)?,
                None => Vec::new(),
            };
        Ok(Said::Nodes(Cluster { hosted, nodes, key, authorities }))
    }

    /// A server alone on several cores: the cluster of the nodes `core-1` and on, which it hosts all, so nothing of it
    /// goes over a network and it has no key.
    #[must_use]
    pub fn of_cores(count: usize) -> Cluster {
        let hosted: Vec<String> = (1..=count).map(|core| format!("core-{core}")).collect();
        let nodes = hosted.iter().map(|name| Node { name: name.clone(), url: String::new() }).collect();
        Cluster { hosted, nodes, key: String::new(), authorities: Vec::new() }
    }

    /// The nodes this server hosts, in the order it was given them.
    #[must_use]
    pub fn hosted(&self) -> &[String] {
        &self.hosted
    }

    /// The folder of a server's logs made ready for their first event: told the cores, as `keep` tells it, once the
    /// program is known to be placed on the nodes, so that a program refused leaves the folder as it was, and may then
    /// be started on one core.
    ///
    /// # Errors
    /// A program that cannot be placed on many nodes, with why, or a folder that cannot be written.
    pub fn begin(&self, prog: &skelpy_core::check::program::Program, log: &Path) -> Result<(), String> {
        if let Some(own) = self.hosted.first() {
            self.placed(prog, own)?;
        }
        self.keep(log)
    }

    /// A folder told on how many cores the logs in it are written, by a server alone on several, before the first is:
    /// the server that opens it later runs on as many, and a copy of the folder says it as the folder does. Of a
    /// server of a cluster of many, whose nodes its environment names, nothing.
    ///
    /// # Errors
    /// A folder that cannot be written.
    pub fn keep(&self, log: &Path) -> Result<(), String> {
        if self.networked() || self.hosted.len() < 2 || written_on(log)? == Some(self.hosted.len()) {
            return Ok(());
        }
        let said = format!("{}\n", self.hosted.len());
        let made = disk::make_dir(log).and_then(|()| disk::replace_file(&log.join(CORES), said.as_bytes()));
        made.map_err(|why| format!("{} cannot be written: {why}", log.display()))
    }

    /// Where the program's domains are, from a node.
    ///
    /// # Errors
    /// A program that cannot be placed on many nodes, with why.
    pub fn placed(&self, prog: &skelpy_core::check::program::Program, own: &str) -> Result<Placed, String> {
        Placed::new(prog, own, &self.names())
    }

    /// Where a node this server hosts keeps its log, given where the server keeps its own: there, when it hosts one
    /// node, and in a folder of the node's name inside it, when it hosts several.
    #[must_use]
    pub fn log_of(&self, log: &Path, node: &str) -> PathBuf {
        if self.hosted.len() > 1 { log.join(node) } else { log.to_path_buf() }
    }

    pub(crate) fn names(&self) -> Vec<String> {
        self.nodes.iter().map(|node| node.name.clone()).collect()
    }

    // Whether the nodes this server does not host are reached over a network: not when it hosts them all.
    pub(crate) fn networked(&self) -> bool {
        !self.key.is_empty()
    }
}

/// The logs a folder holds for a server, each with the node it is of: one with no name, or those of several nodes, each
/// by its node's.
pub type Logs = Vec<(Option<String>, PathBuf)>;

/// The logs a folder holds for a server: the folder itself, of a server alone on one core or of one node, with no
/// name; and of a server that hosts several nodes, as one on several cores does, the log of each, with its name.
#[must_use]
pub fn logs_in(cluster: Option<&Cluster>, log: &Path) -> Logs {
    match cluster.filter(|cluster| cluster.hosted.len() > 1) {
        Some(cluster) => cluster.hosted.iter().map(|node| (Some(node.clone()), cluster.log_of(log, node))).collect(),
        None => vec![(None, log.to_path_buf())],
    }
}

/// Where a copy of the logs of a folder goes, asked at a path: the path, for one log, which its world puts there; and
/// for those of several nodes, a folder that holds a copy of each under its node's name, and says the cores as the
/// folder of the logs does. It is the path, or, when that is a folder of something else, a folder in it of the name
/// of the logs' own.
///
/// # Errors
/// A path that holds a log of one node, which a copy of several does not take the place of, or that cannot be written.
pub fn copies_in(cluster: Option<&Cluster>, log: &Path, dest: &str) -> Result<(String, Vec<String>), String> {
    let Some(cluster) = cluster.filter(|cluster| cluster.hosted.len() > 1) else {
        return Ok((dest.to_string(), vec![dest.to_string()]));
    };
    let given = Path::new(dest);
    // A folder that holds the logs of these nodes already is a copy of them, which this one takes the place of.
    let copy_of_several =
        written_on(given).ok().flatten().is_some() || cluster.hosted.iter().any(|node| store::holds(&given.join(node)));
    let to = match (given.is_dir() && !copy_of_several && !store::holds(given), log.file_name()) {
        (true, Some(name)) => given.join(name),
        _ => given.to_path_buf(),
    };
    if store::holds(&to) {
        return Err(format!(
            "{} holds the log of one node, and this is a copy of the logs of {}: it does not take its place",
            to.display(),
            cluster.hosted.join(", ")
        ));
    }
    disk::make_dir(&to).map_err(|why| format!("{}: {why}", to.display()))?;
    cluster.keep(&to)?;
    let each = cluster.hosted.iter().map(|node| to.join(node).to_string_lossy().into_owned()).collect();
    Ok((to.to_string_lossy().into_owned(), each))
}

/// What is kept of the logs that copies took the place of.
#[derive(Debug)]
pub enum Kept {
    /// Nothing: each copy held every event of its log.
    Nothing,
    /// The log of a server of one node, beside its place.
    Log(Replaced),
    /// The logs of the nodes of a server that hosts several, together in a folder beside the server's.
    Logs(PathBuf),
}

/// Copies put back in place of the logs a folder holds for a server, each in the place of its node's, as `restore`
/// puts one back, while nothing holds them. Each copy is made whole beside its log before any takes its place, so
/// what stops the making of one, as a full disk, leaves every log as it was. The logs of several nodes are kept
/// together when the copy of any lacks an event of its own: each that is there, one with no event too, in one folder
/// beside the server's, under its node's name as a copy of them is, so what is kept is the server as it was, and a
/// restore of the folder puts it back whole.
///
/// # Errors
/// What `restore` refuses of a log: every log is then as it was. Or a disk that refuses as a copy takes the place of
/// its log, or as the logs are put together, which is said with the logs that are their copies' by then and where
/// those they were are.
pub fn put_back(
    cluster: Option<&Cluster>,
    log: &Path,
    logs: &[(Option<String>, PathBuf)],
    copies: &[PathBuf],
) -> Result<Kept, String> {
    let several = cluster.filter(|cluster| cluster.hosted.len() > 1);
    let made: Vec<Ready> =
        logs.iter().zip(copies).map(|((_, log), copy)| ready(log, copy)).collect::<Result<_, _>>()?;
    let keep = if several.is_some() && made.iter().any(Ready::lacks) { Keep::Always } else { Keep::Lacked };
    // What was done by the time the disk refuses, for one who has to finish it by hand.
    let mut kept: Vec<(String, Replaced)> = Vec::new();
    let done = |kept: &[(String, Replaced)], at: usize| {
        let of_copies: Vec<String> = logs[..at].iter().map(|(_, log)| log.display().to_string()).collect();
        let were: Vec<String> = kept.iter().map(|(_, held)| held.path.display().to_string()).collect();
        match (of_copies.is_empty(), were.is_empty()) {
            (true, _) => String::new(),
            (false, true) => format!("; {} are their copies' by now", of_copies.join(", ")),
            (false, false) => {
                format!(
                    "; {} are their copies' by now, and what they were is in {}",
                    of_copies.join(", "),
                    were.join(", ")
                )
            }
        }
    };
    for (at, (ready, (node, _))) in made.into_iter().zip(logs).enumerate() {
        let replaced = ready.take(keep).map_err(|why| format!("{why}{}", done(&kept, at)))?;
        kept.extend(replaced.map(|replaced| (node.clone().unwrap_or_default(), replaced)));
    }
    match several {
        _ if kept.is_empty() => Ok(Kept::Nothing),
        Some(cluster) => {
            let to = kept_beside(log);
            let trouble = |why: String| format!("{}: {why}{}", to.display(), done(&kept, logs.len()));
            disk::make_dir(&to).map_err(|why| trouble(why.to_string()))?;
            cluster.keep(&to).map_err(trouble)?;
            for (node, held) in &kept {
                disk::rename(&held.path, &to.join(node)).map_err(|why| trouble(why.to_string()))?;
            }
            Ok(Kept::Logs(to))
        }
        None => Ok(kept.pop().map_or(Kept::Nothing, |(_, replaced)| Kept::Log(replaced))),
    }
}

/// The log of a folder whose lock says where the server that holds the folder is asked: the folder itself, of a server
/// of one node, and else the first of the logs in it, since a server says of itself in the lock of each log it holds.
#[must_use]
pub fn asked_at(log: &Path) -> PathBuf {
    match logs_inside(log).first() {
        Some(first) if !store::holds(log) => log.join(first),
        _ => log.to_path_buf(),
    }
}

// On how many cores the logs of a folder were written, when a server alone on several wrote them.
fn written_on(log: &Path) -> Result<Option<usize>, String> {
    let file = log.join(CORES);
    let Ok(said) = std::fs::read_to_string(&file) else { return Ok(None) };
    match said.trim().parse::<usize>() {
        Ok(count) if (2..=CORES_MOST).contains(&count) => Ok(Some(count)),
        _ => Err(format!("{} does not say on how many cores the logs beside it were written", file.display())),
    }
}

// The folders inside one that each hold the log of a node, by their names in order: those of the nodes of a server
// that hosts several. What a log keeps of itself in its own folder, as it was before a changed program wrote in it or
// a copy that is taking its place, is no node's, nor is what is not named as a node is, as the log of a node kept
// beside it under its name and `.replaced`.
fn logs_inside(dir: &Path) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> = read
        .filter_map(Result::ok)
        .filter(|entry| store::holds(&entry.path()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_node_name(name) && !store::NAMES.contains(&name.as_str()))
        .collect();
    names.sort();
    names
}

// The scheme and the host of an address, `http://127.0.0.1:4173`.
fn address_of(url: &str) -> Option<(String, String)> {
    let uri: hyper::Uri = url.parse().ok()?;
    let scheme = uri.scheme_str()?.to_ascii_lowercase();
    let host = uri.host()?.to_ascii_lowercase();
    (scheme == "http" || scheme == "https").then_some((scheme, host))
}
