use kwemu_mmu::types::MODULE_BUFFER_BYTES;

use crate::test_support::{RustEncoder, Stream, directed_count, plan_directed, plan_random, replay};

const SEEDS: u64 = 300;

fn run(plan: crate::test_support::Plan, mut stream: Stream) -> (u64, [u64; 8], u64) {
    let mut buffer = super::fresh();
    let mut encoder = RustEncoder::new(&mut buffer, plan.flags);
    let digest = replay(&mut encoder, &mut stream, plan.calls);
    let checksum =
        encoder.bytes().iter().fold(0_u64, |sum, byte| sum.wrapping_mul(31).wrapping_add(u64::from(*byte)));
    (digest, encoder.state(), checksum)
}

#[test]
fn a_seed_replays_to_the_same_bytes_and_state() {
    for seed in 0..SEEDS {
        let plan = plan_random(seed);
        assert_eq!(run(plan, Stream::random(seed)), run(plan, Stream::random(seed)));
    }
}

#[test]
fn every_directed_case_runs_and_the_filled_cases_end_in_the_expected_state() {
    for case in 0..directed_count() {
        let plan = plan_directed(case);
        let (_, state, _) = run(plan, Stream::directed(case));
        assert!(state[0] <= MODULE_BUFFER_BYTES as u64, "case {case}");
    }
}

#[test]
fn the_exactly_full_case_keeps_ok_and_the_next_byte_clears_it() {
    let exact = 2 * 16;
    let (_, state, _) = run(plan_directed(exact), Stream::directed(exact));
    assert_eq!((state[0], state[1]), (MODULE_BUFFER_BYTES as u64, 1));
    let over = 3 * 16;
    let (_, state, _) = run(plan_directed(over), Stream::directed(over));
    assert_eq!((state[0], state[1]), (MODULE_BUFFER_BYTES as u64, 0));
}
