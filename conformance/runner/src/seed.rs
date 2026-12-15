//! The generator of a seed, written from its specification (`docs/spec/seed.md`) alone, against the examples of
//! `conformance/spec/seeds.json`, which the TypeScript build makes: a seed one build found is replayed by another.

/// The numbers of a seed, as their states: a number is its state divided by 2³².
struct Numbers(u32);

impl Numbers {
    fn of(seed: u32) -> Self {
        let first = seed.wrapping_mul(2_654_435_761);
        Numbers(if first == 0 { 1 } else { first })
    }

    fn next(&mut self) -> u32 {
        self.0 = step(self.0);
        self.0
    }
}

fn step(mut state: u32) -> u32 {
    state ^= state << 13;
    state ^= state >> 17;
    state ^= state << 5;
    state
}

/// The `n`th identity a seed hands out.
fn identity(seed: u32, n: u32) -> [u8; 16] {
    let mut state = (seed ^ 0x9E37_79B9).wrapping_mul(2_654_435_761) ^ n.wrapping_add(1).wrapping_mul(0x85EB_CA6B);
    if state == 0 {
        state = 1;
    }
    let mut out = [0; 16];
    for chunk in out.chunks_mut(4) {
        state = step(state);
        chunk.copy_from_slice(&state.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Deserialize)]
    struct Spec {
        numbers: Vec<Numbered>,
        identities: Vec<Identity>,
        cluster: Vec<OfNode>,
    }

    #[derive(Deserialize)]
    struct Numbered {
        seed: u32,
        states: Vec<u32>,
    }

    #[derive(Deserialize)]
    struct Identity {
        seed: u32,
        n: u32,
        hex: String,
    }

    #[derive(Deserialize)]
    struct OfNode {
        seed: u32,
        node: char,
        n: u32,
        hex: String,
    }

    fn spec() -> Spec {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../spec/seeds.json");
        serde_json::from_str(&std::fs::read_to_string(path).expect("the examples are there")).expect("they are JSON")
    }

    fn hex(bytes: &[u8]) -> String {
        use std::fmt::Write;
        bytes.iter().fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
    }

    #[test]
    fn a_seed_gives_its_numbers() {
        for example in spec().numbers {
            let mut numbers = Numbers::of(example.seed);
            let made: Vec<u32> = example.states.iter().map(|_| numbers.next()).collect();
            assert_eq!(made, example.states, "seed {}", example.seed);
        }
    }

    #[test]
    fn a_seed_hands_out_its_identities() {
        for example in spec().identities {
            assert_eq!(
                hex(&identity(example.seed, example.n)),
                example.hex,
                "seed {} identity {}",
                example.seed,
                example.n
            );
        }
    }

    #[test]
    fn a_node_hands_out_those_of_its_seed() {
        for example in spec().cluster {
            let seed = example.seed.wrapping_mul(31).wrapping_add(u32::from(example.node));
            assert_eq!(hex(&identity(seed, example.n)), example.hex, "seed {} node {}", example.seed, example.node);
        }
    }
}
