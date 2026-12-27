# The generator of a seed

Status: a specification, held by the tests and the conformance suite ([foundation roadmap](../foundation-roadmap.md),
step A4). `skelpy test --simulate` chooses what a server meets between the lines of a test by a seed, and a test that
breaks is said with its seed, which `--seed` replays: the numbers a seed gives, and the identities it hands out, are
the same on every machine and in every build, so a seed one build found is replayed by another. What each number
chooses is the simulation's, which the [reference](../reference.md#commands) describes.

## The numbers

A seed is a whole number from 0 to 2³² − 1; the command gives them from 1. The generator keeps a state of 32 bits, a
whole number from 0 to 2³² − 1, and all of its arithmetic is of 32 bits, what is carried past them dropped:

1. The first state is the seed times 2654435761, of 32 bits; a first state of 0 is 1.
2. Each number is made by three steps of the state, each of 32 bits: the state is the state xor the state shifted left
   by 13; then the state xor the state shifted right by 17; then the state xor the state shifted left by 5.
3. The number is the state divided by 2³²: a number from 0 up to, and not, 1.

A choice of one of `n` things takes the number times `n`, rounded down. A chance `p` takes place when the number is
less than `p`.

## The values of a test

What a test `for all (...)` is tried with ([reference](../reference.md#a-test-for-all-the-values-of-a-kind)) is chosen
by a generator of its own, which is that of the seed xor 2246822507 (`0x85EBCA6B`), so that what a server meets with a
seed is the same whatever the values take. `skelpy test` runs such a test with the seeds from 1 to as many as `--runs`
says, or as try once each number and text that its lines write, at least 100 and at most 1000.

A whole number from 0 to `m` is one number of the generator times `m` + 1, rounded down, when `m` is below 2³²; a
greater one takes four states, the first the most significant, as a number of 128 bits, and is what is left of it
divided by `m` + 1. Which value the numbers make is the build's to choose, and another version may choose better: a
seed gives the same values on every machine in the version that said it.

## The identities

A seed hands out its identities in order, the `n`th from 0, each 16 bytes:

1. The state is the seed xor 2654435769 (`0x9E3779B9`), times 2654435761, xor `n` + 1 times 2246822507
   (`0x85EBCA6B`), each of 32 bits; a state of 0 is 1.
2. Four times, the state takes the three steps of a number, and is written as four bytes, the most significant first.

On a cluster of the simulation, the node whose name is one letter hands out the identities of the seed times 31, plus
the code of its letter, of 32 bits: node `a` those of the seed × 31 + 97.

[`seeds.json`](../../conformance/spec/seeds.json) holds the first numbers of some seeds, as their states, and the first
identities, which the build (`crates/skelpy-core/tests/seeds.rs`, and the tests of its simulation) and the runner of the
conformance suite each make and compare.
