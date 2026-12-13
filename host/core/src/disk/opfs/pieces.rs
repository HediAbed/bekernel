#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Piece {
    pub extent: u64,
    pub in_extent: u64,
    pub start: u64,
    pub end: u64,
}

impl Piece {
    pub fn length(&self) -> usize {
        usize::try_from(self.end - self.start).unwrap_or(usize::MAX)
    }
}

pub fn pieces(offset: u64, length: u64, extent_bytes: u64) -> Vec<Piece> {
    let end = offset + length;
    let mut found = Vec::new();
    let mut position = offset;
    while position < end {
        let extent = position / extent_bytes;
        let stop = end.min((extent + 1) * extent_bytes);
        found.push(Piece {
            extent,
            in_extent: position - extent * extent_bytes,
            start: position - offset,
            end: stop - offset,
        });
        position = stop;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXTENT: u64 = 1000;

    #[test]
    fn a_range_inside_one_extent_is_one_piece() {
        assert_eq!(pieces(10, 20, EXTENT), [Piece { extent: 0, in_extent: 10, start: 0, end: 20 }]);
    }

    #[test]
    fn a_range_across_a_boundary_is_cut_at_the_boundary_and_keeps_offsets_relative_to_its_start() {
        assert_eq!(
            pieces(990, 2020, EXTENT),
            [
                Piece { extent: 0, in_extent: 990, start: 0, end: 10 },
                Piece { extent: 1, in_extent: 0, start: 10, end: 1010 },
                Piece { extent: 2, in_extent: 0, start: 1010, end: 2010 },
                Piece { extent: 3, in_extent: 0, start: 2010, end: 2020 },
            ]
        );
    }

    #[test]
    fn a_range_that_ends_exactly_on_a_boundary_has_no_empty_piece() {
        assert_eq!(pieces(500, 500, EXTENT).len(), 1);
        assert_eq!(pieces(500, 0, EXTENT), Vec::<Piece>::new());
    }

    #[test]
    fn offsets_past_four_gibibytes_do_not_wrap() {
        let far = 17_179_869_184 - 4096;
        let found = pieces(far, 4096, 8 * 1_048_576);
        assert_eq!(found, [Piece { extent: 2047, in_extent: 8_388_608 - 4096, start: 0, end: 4096 }]);
    }
}
