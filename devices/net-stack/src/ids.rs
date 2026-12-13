use std::cell::Cell;

pub type ConnId = u32;
pub type FlowId = u32;
pub type TimerId = u32;
pub type Token = u32;

pub fn next_unused(counter: &Cell<u32>, in_use: impl Fn(u32) -> bool) -> u32 {
    let mut candidate = counter.get().wrapping_add(1);
    while in_use(candidate) {
        candidate = candidate.wrapping_add(1);
    }
    counter.set(candidate);
    candidate
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_ids_that_are_in_use_after_wrapping() {
        let counter = Cell::new(u32::MAX - 1);
        assert_eq!(next_unused(&counter, |_| false), u32::MAX);
        assert_eq!(next_unused(&counter, |id| id == 0 || id == 1), 2);
        assert_eq!(next_unused(&counter, |_| false), 3);
    }
}
