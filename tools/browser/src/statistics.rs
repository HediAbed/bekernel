const PAIR: usize = 2;

pub fn median(values: &[u64]) -> Option<u64> {
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let middle = sorted.len() / PAIR;
    if sorted.len() % PAIR == 1 {
        return sorted.get(middle).copied();
    }
    let (low, high) = (*sorted.get(middle.checked_sub(1)?)?, *sorted.get(middle)?);
    Some((low + high).div_ceil(PAIR as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_median_of_an_odd_count_is_the_middle_value() {
        assert_eq!(median(&[30, 10, 20]), Some(20));
    }

    #[test]
    fn the_median_of_an_even_count_is_the_rounded_mean_of_the_two_middle_values() {
        assert_eq!(median(&[10, 40, 20, 30]), Some(25));
        assert_eq!(median(&[1, 2]), Some(2));
    }

    #[test]
    fn there_is_no_median_of_nothing() {
        assert_eq!(median(&[]), None);
    }
}
