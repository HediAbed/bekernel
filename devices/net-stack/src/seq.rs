pub const fn diff(a: u32, b: u32) -> i32 {
    a.wrapping_sub(b).cast_signed()
}

pub const fn lt(a: u32, b: u32) -> bool {
    diff(a, b) < 0
}

pub const fn le(a: u32, b: u32) -> bool {
    diff(a, b) <= 0
}

pub const fn add(a: u32, n: u32) -> u32 {
    a.wrapping_add(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orders_across_the_wrap() {
        assert!(lt(u32::MAX, 1));
        assert!(le(5, 5));
        assert!(!lt(1, u32::MAX));
        assert_eq!(diff(2, u32::MAX), 3);
        assert_eq!(add(u32::MAX, 2), 1);
    }
}
