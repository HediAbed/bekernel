use device_kit::Host;

use crate::backing::Backing;
use crate::error::GpuError;
use crate::formats::ByteOrder;
use crate::resource::Resource;
use crate::wire::{BYTES_PER_PIXEL, Rect};

const ALPHA_OPAQUE: u8 = 0xff;
const PIXEL_BYTES: usize = 4;

fn gather_into(
    host: &mut impl Host,
    backing: &Backing,
    image: &mut [u8],
    source: u64,
    length: u64,
    destination: u64,
) -> Result<u64, GpuError> {
    backing.gather(source, length, destination, |segment| {
        let start = usize::try_from(segment.destination).map_err(|_| GpuError::InvalidParameter)?;
        let taken = usize::try_from(segment.length).map_err(|_| GpuError::InvalidParameter)?;
        let target = image.get_mut(start..start.saturating_add(taken)).ok_or(GpuError::InvalidParameter)?;
        host.read_guest(segment.address, target).map_err(|_| GpuError::InvalidParameter)
    })
}

fn convert_row(staging: &[u8], image: &mut [u8], order: ByteOrder) {
    let pixels = staging.as_chunks::<PIXEL_BYTES>().0.iter().zip(image.as_chunks_mut::<PIXEL_BYTES>().0);
    for (source, target) in pixels {
        let channel = |offset: u8| source.get(usize::from(offset)).copied().unwrap_or_default();
        *target = [channel(order.blue), channel(order.green), channel(order.red), ALPHA_OPAQUE];
    }
}

struct Rows {
    stride: u64,
    row: u64,
    rect: Rect,
    offset: u64,
}

impl Rows {
    fn source(&self, line: u64) -> u64 {
        self.offset.saturating_add(line * self.stride)
    }

    fn destination(&self, line: u64) -> u64 {
        (u64::from(self.rect.y) + line) * self.stride + u64::from(self.rect.x) * BYTES_PER_PIXEL
    }

    fn is_contiguous(&self) -> bool {
        self.row == self.stride
    }
}

fn copy_direct(
    host: &mut impl Host,
    backing: &Backing,
    image: &mut [u8],
    rows: &Rows,
) -> Result<(), GpuError> {
    if rows.is_contiguous() {
        let length = rows.row * u64::from(rows.rect.height);
        gather_into(host, backing, image, rows.source(0), length, rows.destination(0))?;
        return Ok(());
    }
    for line in 0..u64::from(rows.rect.height) {
        gather_into(host, backing, image, rows.source(line), rows.row, rows.destination(line))?;
    }
    Ok(())
}

fn copy_converted(
    host: &mut impl Host,
    backing: &Backing,
    image: &mut [u8],
    rows: &Rows,
    order: ByteOrder,
) -> Result<(), GpuError> {
    let width = usize::try_from(rows.row).map_err(|_| GpuError::OutOfMemory)?;
    let mut staging = Vec::new();
    staging.try_reserve_exact(width).map_err(|_| GpuError::OutOfMemory)?;
    staging.resize(width, 0);
    let mut converted: Option<usize> = None;
    for line in 0..u64::from(rows.rect.height) {
        let gathered = gather_into(host, backing, &mut staging, rows.source(line), rows.row, 0)?;
        let start = usize::try_from(rows.destination(line)).map_err(|_| GpuError::InvalidParameter)?;
        if let Some(earlier) = converted.filter(|_| gathered == 0) {
            image.copy_within(earlier..earlier + width, start);
            continue;
        }
        let target = image.get_mut(start..start + width).ok_or(GpuError::InvalidParameter)?;
        convert_row(&staging, target, order);
        converted = Some(start);
    }
    Ok(())
}

pub fn copy_rect(
    host: &mut impl Host,
    resource: &mut Resource,
    rect: Rect,
    offset: u64,
) -> Result<(), GpuError> {
    let Resource { order, width, backing, host: image, .. } = resource;
    let (Some(backing), Some(image)) = (backing.as_ref().filter(|held| !held.is_empty()), image.as_mut())
    else {
        return Ok(());
    };
    let rows = Rows {
        stride: u64::from(*width) * BYTES_PER_PIXEL,
        row: u64::from(rect.width) * BYTES_PER_PIXEL,
        rect,
        offset,
    };
    if rows.row == 0 {
        return Ok(());
    }
    if order.is_direct() {
        copy_direct(host, backing, image, &rows)
    } else {
        copy_converted(host, backing, image, &rows, *order)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{BACKING_HEADER_BYTES, HEADER_BYTES, put_u32};
    use device_kit::fake::FakeHost;

    const MEMORY: usize = 1 << 12;
    const DIRECT: ByteOrder = ByteOrder { blue: 0, green: 1, red: 2 };
    const SWAPPED: ByteOrder = ByteOrder { blue: 2, green: 1, red: 0 };

    fn backing(entries: &[(u64, u32)]) -> Backing {
        let mut bytes = vec![0; BACKING_HEADER_BYTES];
        put_u32(&mut bytes, HEADER_BYTES + 4, u32::try_from(entries.len()).unwrap());
        for (address, length) in entries {
            bytes.extend_from_slice(&address.to_le_bytes());
            bytes.extend_from_slice(&length.to_le_bytes());
            bytes.extend_from_slice(&[0; 4]);
        }
        Backing::parse(&bytes, u32::try_from(entries.len()).unwrap(), 1 << 20, entries.len()).unwrap()
    }

    fn guest() -> FakeHost {
        let mut host = FakeHost::with_memory(MEMORY);
        host.memory = (0..MEMORY).map(|index| u8::try_from(index % 251).unwrap()).collect();
        host
    }

    fn resource(order: ByteOrder, width: u32, height: u32, entries: &[(u64, u32)]) -> Resource {
        let bytes = usize::try_from(width * height * 4).unwrap();
        Resource {
            order,
            width,
            height,
            backing: Some(backing(entries)),
            host: Some(vec![9; bytes]),
            hosted: true,
        }
    }

    fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
        Rect { x, y, width, height }
    }

    fn image(resource: &Resource) -> &[u8] {
        resource.host.as_deref().unwrap()
    }

    #[test]
    fn copies_a_full_width_range_straight_to_its_rows() {
        let mut target = resource(DIRECT, 4, 3, &[(100, 48)]);
        copy_rect(&mut guest(), &mut target, rect(0, 0, 4, 3), 0).unwrap();
        assert_eq!(image(&target), &guest().memory[100..148]);
    }

    #[test]
    fn copies_a_partial_rectangle_row_by_row_to_its_place() {
        let mut target = resource(DIRECT, 4, 4, &[(100, 64)]);
        copy_rect(&mut guest(), &mut target, rect(1, 1, 2, 2), 24).unwrap();
        let memory = guest().memory;
        let mut expected = vec![9; 64];
        expected[20..28].copy_from_slice(&memory[124..132]);
        expected[36..44].copy_from_slice(&memory[140..148]);
        assert_eq!(image(&target), expected);
    }

    #[test]
    fn follows_a_scattered_backing_and_leaves_what_the_backing_does_not_hold() {
        let mut target = resource(DIRECT, 2, 2, &[(100, 12), (900, 2)]);
        copy_rect(&mut guest(), &mut target, rect(0, 0, 2, 2), 0).unwrap();
        let memory = guest().memory;
        let mut expected = vec![9; 16];
        expected[..12].copy_from_slice(&memory[100..112]);
        expected[12..14].copy_from_slice(&memory[900..902]);
        assert_eq!(image(&target), expected);
    }

    #[test]
    fn converts_each_row_through_the_byte_order_and_makes_it_opaque() {
        let mut target = resource(SWAPPED, 2, 1, &[(100, 8)]);
        copy_rect(&mut guest(), &mut target, rect(0, 0, 2, 1), 0).unwrap();
        let memory = guest().memory;
        let expected =
            [memory[102], memory[101], memory[100], 0xff, memory[106], memory[105], memory[104], 0xff];
        assert_eq!(image(&target), expected);
    }

    #[test]
    fn a_row_the_backing_does_not_reach_repeats_the_row_converted_before_it() {
        let mut target = resource(SWAPPED, 2, 3, &[(100, 8)]);
        copy_rect(&mut guest(), &mut target, rect(0, 0, 2, 3), 0).unwrap();
        let first = image(&target)[..8].to_vec();
        assert_eq!(&image(&target)[8..16], first);
        assert_eq!(&image(&target)[16..], first);
    }

    #[test]
    fn rows_that_gather_nothing_before_any_row_does_are_converted_from_zeroes() {
        let mut target = resource(SWAPPED, 2, 2, &[(100, 0)]);
        copy_rect(&mut guest(), &mut target, rect(0, 0, 2, 2), 0).unwrap();
        assert_eq!(image(&target), [0, 0, 0, 0xff].repeat(4));
    }

    #[test]
    fn a_zero_length_backing_leaves_a_direct_host_copy_alone() {
        let mut target = resource(DIRECT, 4, 4, &[(100, 0)]);
        copy_rect(&mut guest(), &mut target, rect(0, 0, 4, 4), 0).unwrap();
        assert_eq!(image(&target), vec![9; 64]);
    }

    #[test]
    fn a_row_gathered_in_part_keeps_the_staging_bytes_of_the_row_before() {
        let mut target = resource(SWAPPED, 2, 2, &[(100, 12)]);
        copy_rect(&mut guest(), &mut target, rect(0, 0, 2, 2), 0).unwrap();
        let memory = guest().memory;
        let second_row = [memory[110], memory[109], memory[108], 0xff];
        assert_eq!(image(&target)[8..12], second_row);
        assert_eq!(image(&target)[12..16], [memory[106], memory[105], memory[104], 0xff]);
    }

    #[test]
    fn does_nothing_without_a_backing_a_host_copy_or_a_row() {
        let mut bare = resource(DIRECT, 2, 2, &[(100, 16)]);
        bare.backing = None;
        copy_rect(&mut guest(), &mut bare, rect(0, 0, 2, 2), 0).unwrap();
        let mut hostless = resource(DIRECT, 2, 2, &[(100, 16)]);
        hostless.host = None;
        copy_rect(&mut guest(), &mut hostless, rect(0, 0, 2, 2), 0).unwrap();
        assert_eq!(hostless.host, None);
        let mut empty = resource(SWAPPED, 2, 2, &[(100, 16)]);
        copy_rect(&mut guest(), &mut empty, rect(0, 0, 0, 2), 0).unwrap();
        assert_eq!(image(&empty), vec![9; 16]);
    }

    #[test]
    fn a_source_offset_past_the_backing_gathers_nothing() {
        let mut target = resource(DIRECT, 2, 2, &[(100, 16)]);
        copy_rect(&mut guest(), &mut target, rect(0, 0, 2, 2), u64::MAX).unwrap();
        assert_eq!(image(&target), vec![9; 16]);
    }

    #[test]
    fn answers_an_invalid_parameter_when_the_guest_memory_cannot_be_read() {
        let mut target = resource(DIRECT, 2, 2, &[(100, 16)]);
        let mut small = FakeHost::with_memory(64);
        assert_eq!(copy_rect(&mut small, &mut target, rect(0, 0, 2, 2), 0), Err(GpuError::InvalidParameter));
    }
}
