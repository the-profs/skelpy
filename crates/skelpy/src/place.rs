//! `skelpy place`: where each domain of a program runs on many nodes, what stays together, what is spread by row, and
//! why.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_of};
use skelpy_core::check::place::{place_text, plan};
use skelpy_runtime::cluster::{group_domain, node_of, parse_nodes};

/// Runs `skelpy place`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_of(&args.pos[0]) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let prog = match compiled(&file, false) {
        Ok(prog) => prog,
        Err(end) => return end,
    };
    let nodes = match args.value("--nodes").map(parse_nodes).transpose() {
        Ok(nodes) => nodes.map(|nodes| nodes.into_iter().map(|node| node.name).collect::<Vec<_>>()),
        Err(why) => return End::Failed(why),
    };
    let node_of_group = nodes.map(|nodes| move |group: &str| node_of(&nodes, &group_domain(group)).to_string());
    let text = match &node_of_group {
        Some(node) => place_text(&prog, &plan(&prog), Some(node)),
        None => place_text(&prog, &plan(&prog), None),
    };
    println!("{text}");
    End::Code(0)
}
