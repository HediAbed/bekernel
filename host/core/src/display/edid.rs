use device_kit::number::exact_u32;

use super::DisplaySize;

const DEFAULT_WIDTH: u32 = 640;
const DEFAULT_HEIGHT: u32 = 480;
const MAX_DIMENSION: u32 = 4095;
const MIN_DIMENSION: u32 = 64;
const MAX_PIXEL_CLOCK: u64 = 0xffff;
const SHRINK_NUMERATOR: u32 = 99;
const SHRINK_DENOMINATOR: u32 = 100;
const EDID_BYTES: usize = 128;
const EDID_REVISION: u8 = 4;
const DETAILED_TIMING_BYTES: usize = 18;
const DETAILED_TIMING_FLAGS_AT: usize = 17;
const EDID_HEADER: [u8; 8] = [0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x00];
const MANUFACTURER_ID: u16 = (0x2 << 10) | (0xb << 5) | 0xe;
const MANUFACTURER_ID_AT: usize = 8;
const PRODUCT_CODE_AT: usize = 10;
const WEEK_AT: usize = 16;
const YEAR_AT: usize = 17;
const YEAR_ORIGIN: u16 = 1990;
const YEAR: u16 = 2026;
const VERSION_AT: usize = 18;
const REVISION_AT: usize = 19;
const INPUT_AT: usize = 20;
const DIGITAL_INPUT: u8 = 0xa5;
const WIDTH_CM_AT: usize = 21;
const HEIGHT_CM_AT: usize = 22;
const GAMMA_AT: usize = 23;
const GAMMA: u8 = 120;
const FEATURES_AT: usize = 24;
const FEATURES: u8 = 0x06;
const CHROMATICITY_AT: usize = 25;
const CHROMATICITY: [u8; 10] = [0xee, 0x91, 0xa3, 0x54, 0x4c, 0x99, 0x26, 0x0f, 0x50, 0x54];
const ESTABLISHED_TIMINGS_AT: usize = 38;
const ESTABLISHED_TIMINGS_END: usize = 54;
const MM_PER_INCH: f64 = 25.4;
const ROUNDING_DIVISOR: u32 = 2;
const MM_PER_CM: u32 = 10;
const BLANKING_COEFFICIENT: f64 = 460e-6;
const REFRESH_HZ: u64 = 60;
const REFRESH_HZ_FLOAT: f64 = 60.0;
const MIN_VERTICAL_BLANK: u32 = 15;
const VERTICAL_BLANK_PADDING: f64 = 3.0;
const HORIZONTAL_BLANK: u32 = 160;
const CLOCK_HORIZONTAL_PADDING: u64 = 160;
const CLOCK_UNIT: u64 = 10000;
const HORIZONTAL_FRONT_PORCH: u8 = 48;
const HORIZONTAL_SYNC: u8 = 32;
const VERTICAL_FRONT_PORCH: u8 = 3;
const VERTICAL_SYNC: u8 = 6;
const DETAILED_TIMING_AT: usize = 54;
const DETAILED_TIMING_FLAGS: u8 = 0x1a;
const NAME_DESCRIPTOR_AT: usize = 72;
const NAME_DESCRIPTOR_TAG: [u8; 5] = [0, 0, 0, 0xfc, 0];
const DISPLAY_NAME: &[u8; 13] = b"bekernel\n   \0";
const NAME_AT: usize = NAME_DESCRIPTOR_AT + 5;
const RANGE_DESCRIPTOR_TAG: [u8; 5] = [0, 0, 0, 0x10, 0];
const DUMMY_DESCRIPTOR_ONE_AT: usize = 90;
const DUMMY_DESCRIPTOR_TWO_AT: usize = 108;
const CHECKSUM_AT: usize = 127;
const BYTE_MASK: u32 = 0xff;
const BYTE_BITS: u32 = 8;
const NIBBLE_BITS: u32 = 4;
const ONE_BYTE_MODULUS: u32 = 256;
const ESTABLISHED_FILL: u8 = 1;
const ROUNDING: u64 = CLOCK_UNIT / 2;

fn vertical_blank(height: u32) -> u32 {
    let coefficient = BLANKING_COEFFICIENT * REFRESH_HZ_FLOAT;
    let blank = coefficient * (f64::from(height) + VERTICAL_BLANK_PADDING) / (1.0 - coefficient);
    exact_u32(blank.ceil()).unwrap_or(MIN_VERTICAL_BLANK).max(MIN_VERTICAL_BLANK)
}

fn pixel_clock(width: u32, height: u32) -> u64 {
    let columns = u64::from(width) + CLOCK_HORIZONTAL_PADDING;
    let rows = u64::from(height) + u64::from(vertical_blank(height));
    (columns * rows * REFRESH_HZ + ROUNDING) / CLOCK_UNIT
}

fn shrunk(side: u32) -> u32 {
    (side * SHRINK_NUMERATOR / SHRINK_DENOMINATOR).max(MIN_DIMENSION)
}

#[must_use]
pub fn fit_gpu_size(size: DisplaySize) -> DisplaySize {
    let mut width = if size.width == 0 { DEFAULT_WIDTH } else { size.width };
    let mut height = if size.height == 0 { DEFAULT_HEIGHT } else { size.height };
    if width > MAX_DIMENSION || height > MAX_DIMENSION {
        let largest = width.max(height);
        width = (u64::from(width) * u64::from(MAX_DIMENSION) / u64::from(largest))
            .try_into()
            .unwrap_or(MAX_DIMENSION);
        height = (u64::from(height) * u64::from(MAX_DIMENSION) / u64::from(largest))
            .try_into()
            .unwrap_or(MAX_DIMENSION);
    }
    width = width.clamp(MIN_DIMENSION, MAX_DIMENSION);
    height = height.clamp(MIN_DIMENSION, MAX_DIMENSION);
    while pixel_clock(width, height) > MAX_PIXEL_CLOCK && (width > MIN_DIMENSION || height > MIN_DIMENSION) {
        width = shrunk(width);
        height = shrunk(height);
    }
    DisplaySize { width, height }
}

fn physical_millimetres(pixels: u32, dpi: Option<f64>) -> u32 {
    dpi.filter(|dpi| *dpi > 0.0)
        .and_then(|dpi| exact_u32((f64::from(pixels) * MM_PER_INCH / dpi).round()))
        .unwrap_or(0)
}

fn low_byte(value: u32) -> u8 {
    u8::try_from(value & BYTE_MASK).unwrap_or_default()
}

fn write_identity(edid: &mut [u8; EDID_BYTES]) {
    edid[..EDID_HEADER.len()].copy_from_slice(&EDID_HEADER);
    let manufacturer = MANUFACTURER_ID.to_be_bytes();
    edid[MANUFACTURER_ID_AT..MANUFACTURER_ID_AT + manufacturer.len()].copy_from_slice(&manufacturer);
    edid[PRODUCT_CODE_AT] = 1;
    edid[WEEK_AT] = 1;
    edid[YEAR_AT] = u8::try_from(YEAR - YEAR_ORIGIN).unwrap_or_default();
    edid[VERSION_AT] = 1;
    edid[REVISION_AT] = EDID_REVISION;
    edid[INPUT_AT] = DIGITAL_INPUT;
}

fn centimetres(millimetres: u32) -> u8 {
    u8::try_from((millimetres + MM_PER_CM / ROUNDING_DIVISOR) / MM_PER_CM).unwrap_or(u8::MAX)
}

fn write_display_description(edid: &mut [u8; EDID_BYTES], wide: u32, high: u32) {
    edid[WIDTH_CM_AT] = centimetres(wide);
    edid[HEIGHT_CM_AT] = centimetres(high);
    edid[GAMMA_AT] = GAMMA;
    edid[FEATURES_AT] = FEATURES;
    edid[CHROMATICITY_AT..CHROMATICITY_AT + CHROMATICITY.len()].copy_from_slice(&CHROMATICITY);
    edid[ESTABLISHED_TIMINGS_AT..ESTABLISHED_TIMINGS_END].fill(ESTABLISHED_FILL);
}

fn write_detailed_timing(edid: &mut [u8; EDID_BYTES], size: DisplaySize, wide: u32, high: u32) {
    let blank = vertical_blank(size.height);
    let clock = u32::try_from(pixel_clock(size.width, size.height).min(MAX_PIXEL_CLOCK)).unwrap_or_default();
    let (size_wide, size_high) = (wide.min(MAX_DIMENSION), high.min(MAX_DIMENSION));
    let nibble = |upper: u32, lower: u32| low_byte((upper << NIBBLE_BITS) | lower);
    let mut timing = [0_u8; DETAILED_TIMING_BYTES];
    let head = [
        low_byte(clock),
        low_byte(clock >> BYTE_BITS),
        low_byte(size.width),
        low_byte(HORIZONTAL_BLANK),
        nibble(size.width >> BYTE_BITS, HORIZONTAL_BLANK >> BYTE_BITS),
        low_byte(size.height),
        low_byte(blank),
        nibble(size.height >> BYTE_BITS, blank >> BYTE_BITS),
        HORIZONTAL_FRONT_PORCH,
        HORIZONTAL_SYNC,
        (VERTICAL_FRONT_PORCH << NIBBLE_BITS) | VERTICAL_SYNC,
        0,
        low_byte(size_wide),
        low_byte(size_high),
        nibble(size_wide >> BYTE_BITS, size_high >> BYTE_BITS),
    ];
    timing[..head.len()].copy_from_slice(&head);
    timing[DETAILED_TIMING_FLAGS_AT] = DETAILED_TIMING_FLAGS;
    edid[DETAILED_TIMING_AT..DETAILED_TIMING_AT + DETAILED_TIMING_BYTES].copy_from_slice(&timing);
}

fn write_descriptors(edid: &mut [u8; EDID_BYTES]) {
    edid[NAME_DESCRIPTOR_AT..NAME_DESCRIPTOR_AT + NAME_DESCRIPTOR_TAG.len()]
        .copy_from_slice(&NAME_DESCRIPTOR_TAG);
    edid[NAME_AT..NAME_AT + DISPLAY_NAME.len()].copy_from_slice(DISPLAY_NAME);
    for at in [DUMMY_DESCRIPTOR_ONE_AT, DUMMY_DESCRIPTOR_TWO_AT] {
        edid[at..at + RANGE_DESCRIPTOR_TAG.len()].copy_from_slice(&RANGE_DESCRIPTOR_TAG);
    }
}

fn write_checksum(edid: &mut [u8; EDID_BYTES]) {
    let sum: u32 = edid[..CHECKSUM_AT].iter().map(|byte| u32::from(*byte)).sum();
    edid[CHECKSUM_AT] = low_byte((ONE_BYTE_MODULUS - (sum & BYTE_MASK)) & BYTE_MASK);
}

#[must_use]
pub fn make_edid(size: DisplaySize, dpi: Option<f64>) -> Vec<u8> {
    let mut edid = [0_u8; EDID_BYTES];
    let bounded =
        DisplaySize { width: size.width.min(MAX_DIMENSION), height: size.height.min(MAX_DIMENSION) };
    let wide = physical_millimetres(size.width, dpi);
    let high = physical_millimetres(size.height, dpi);
    write_identity(&mut edid);
    write_display_description(&mut edid, wide, high);
    write_detailed_timing(&mut edid, bounded, wide, high);
    write_descriptors(&mut edid);
    write_checksum(&mut edid);
    edid.to_vec()
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use sha2::{Digest, Sha256};

    use super::*;

    #[test]
    fn a_size_that_fits_is_left_alone_and_the_build_machine_size_fits() {
        let size = DisplaySize { width: 1280, height: 800 };
        assert_eq!(fit_gpu_size(size), size);
    }

    #[test]
    fn a_zero_size_falls_back_to_the_default_and_a_huge_one_is_scaled_into_range() {
        assert_eq!(
            fit_gpu_size(DisplaySize { width: 0, height: 0 }),
            DisplaySize { width: 640, height: 480 }
        );
        let scaled = fit_gpu_size(DisplaySize { width: 8000, height: 4000 });
        assert!(scaled.width <= MAX_DIMENSION && scaled.height <= MAX_DIMENSION);
        assert!(pixel_clock(scaled.width, scaled.height) <= MAX_PIXEL_CLOCK);
    }

    #[test]
    fn the_block_has_a_header_a_name_and_a_checksum_that_sums_to_zero() {
        let edid = make_edid(DisplaySize { width: 1280, height: 800 }, None);
        assert_eq!(edid.len(), EDID_BYTES);
        assert_eq!(&edid[..EDID_HEADER.len()], &EDID_HEADER);
        assert_eq!(&edid[NAME_AT..NAME_AT + 8], b"bekernel");
        assert_eq!(edid.iter().map(|byte| u32::from(*byte)).sum::<u32>() % ONE_BYTE_MODULUS, 0);
    }

    #[test]
    fn the_detailed_timing_names_the_resolution() {
        let edid = make_edid(DisplaySize { width: 1280, height: 800 }, None);
        let at = DETAILED_TIMING_AT;
        assert_eq!(u16::from(edid[at + 2]) | (u16::from(edid[at + 4] >> 4) << 8), 1280);
        assert_eq!(u16::from(edid[at + 5]) | (u16::from(edid[at + 7] >> 4) << 8), 800);
    }

    #[test]
    fn a_dpi_gives_the_physical_size_in_centimetres() {
        let edid = make_edid(DisplaySize { width: 960, height: 600 }, Some(96.0));
        assert_eq!((edid[WIDTH_CM_AT], edid[HEIGHT_CM_AT]), (25, 16));
    }

    struct Frozen {
        size: DisplaySize,
        dpi: Option<f64>,
        fitted: DisplaySize,
        sha256: &'static str,
    }

    fn frozen() -> [Frozen; 5] {
        let size = |width, height| DisplaySize { width, height };
        [
            Frozen {
                size: size(1365, 768),
                dpi: Some(96.0),
                fitted: size(1365, 768),
                sha256: "0ef1481ea2fd202986a749ef56e6964b65b4aa9cee3c5f04e902fc79881108d2",
            },
            Frozen {
                size: size(800, 600),
                dpi: None,
                fitted: size(800, 600),
                sha256: "7f9100c5c10f0ad6f00191f2e953ae1451995153f8d1cb2ed7cc2c44bc67a65c",
            },
            Frozen {
                size: size(1920, 1080),
                dpi: Some(144.0),
                fitted: size(1920, 1080),
                sha256: "3c43d03d5c8e8a38e4a3010f44ba43ed55e77c123fd0901a869d5e32036ff39d",
            },
            Frozen {
                size: size(5000, 10),
                dpi: None,
                fitted: size(4095, 64),
                sha256: "b9ed1331e424d4c7dc56b451ac9f428eed1d59cc0114918d4adf3feac6d24520",
            },
            Frozen {
                size: size(640, 480),
                dpi: Some(0.0),
                fitted: size(640, 480),
                sha256: "97903b1b2f6b48b5dacd9aed759a1832fddcd351640f0d2906b42fd472213524",
            },
        ]
    }

    #[test]
    fn the_blocks_are_byte_for_byte_the_recorded_ones() {
        for case in frozen() {
            let edid = make_edid(case.size, case.dpi);
            let digest = Sha256::digest(&edid).iter().fold(String::new(), |mut text, byte| {
                write!(text, "{byte:02x}").unwrap();
                text
            });
            assert_eq!(digest, case.sha256, "{:?}", case.size);
        }
    }

    #[test]
    fn the_sizes_are_fitted_to_the_recorded_values() {
        for case in frozen() {
            assert_eq!(fit_gpu_size(case.size), case.fitted, "{:?}", case.size);
        }
    }
}
