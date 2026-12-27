//! The order in which what calls one another is settled: each after the ones it calls, and those that call one another,
//! however far round, together, as what is so of one of them is so of each.

/// The rounds of `n` things that call one another, each thing by its place and `calls` the ones it calls: each round
/// after the ones it calls. As Tarjan finds them, with the walk kept apart from the stack, as a chain of calls is as long
/// as a program makes it.
///
/// # Panics
///
/// Never: what a walk comes back from was walked, and is among the ones met and not settled.
#[must_use]
pub fn called_first(n: usize, calls: impl Fn(usize) -> Vec<usize>) -> Vec<Vec<usize>> {
    struct Walk {
        at: usize,
        left: Vec<usize>,
        // The first met of the ones that this one comes back to.
        back: usize,
    }
    let mut order = Vec::new();
    // When each was met, and whether its round is known.
    let mut met: Vec<Option<usize>> = vec![None; n];
    let mut settled = vec![false; n];
    let mut count = 0;
    let mut open: Vec<usize> = Vec::new();
    let mut path: Vec<Walk> = Vec::new();
    for start in 0..n {
        let mut next = met[start].is_none().then_some(start);
        loop {
            if let Some(at) = next.take() {
                met[at] = Some(count);
                open.push(at);
                let mut left = calls(at);
                left.reverse();
                path.push(Walk { at, left, back: count });
                count += 1;
            }
            let Some(walk) = path.last_mut() else { break };
            if let Some(called) = walk.left.pop() {
                match met[called] {
                    None => next = Some(called),
                    Some(at) if !settled[called] => walk.back = walk.back.min(at),
                    Some(_) => {}
                }
                continue;
            }
            let Walk { at, back, .. } = path.pop().expect("the one walked");
            if let Some(caller) = path.last_mut() {
                caller.back = caller.back.min(back);
            }
            if met[at] == Some(back) {
                let from = open.iter().rposition(|one| *one == at).expect("met and open");
                let round = open.split_off(from);
                for one in &round {
                    settled[*one] = true;
                }
                order.push(round);
            }
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::called_first;

    #[test]
    fn each_round_is_after_the_ones_it_calls() {
        // 0 calls 1 and 2, 1 and 2 call one another, 2 calls 3, and 4 calls itself.
        let calls = [vec![1, 2], vec![2], vec![1, 3], vec![], vec![4]];
        assert_eq!(called_first(5, |at| calls[at].clone()), [vec![3], vec![1, 2], vec![0], vec![4]]);
    }

    #[test]
    fn a_long_chain_is_walked_off_the_stack() {
        let n = 200_000;
        let rounds = called_first(n, |at| if at + 1 < n { vec![at + 1] } else { Vec::new() });
        assert_eq!(rounds.len(), n);
        assert_eq!(rounds[0], [n - 1]);
    }
}
