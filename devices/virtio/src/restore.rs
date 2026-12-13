use crate::queue::Geometry;
use device_kit::number::{exact_u16, exact_u32, exact_u64};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedQueue {
    pub geometry: Geometry,
    pub last_avail: u16,
}

#[must_use]
pub fn saved_queue(num: f64, desc: f64, avail: f64, used: f64, last_avail: f64) -> Option<SavedQueue> {
    Some(SavedQueue {
        geometry: Geometry {
            num: exact_u32(num)?,
            desc: exact_u64(desc)?,
            avail: exact_u64(avail)?,
            used: exact_u64(used)?,
        },
        last_avail: exact_u16(last_avail)?,
    })
}

#[must_use]
pub fn saved_device(status: f64, isr: f64) -> Option<(u32, u32)> {
    Some((exact_u32(status)?, exact_u32(isr)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_numbers_a_snapshot_holds_as_they_are() {
        let saved = saved_queue(8.0, 4096.0, 8192.0, 12288.0, 65535.0).unwrap();
        assert_eq!(saved.geometry, Geometry { num: 8, desc: 4096, avail: 8192, used: 12288 });
        assert_eq!(saved.last_avail, u16::MAX);
        assert_eq!(saved_device(7.0, 3.0), Some((7, 3)));
    }

    #[test]
    fn refuses_a_number_that_a_wasm_integer_would_silently_change() {
        for bad in [-1.0, 1.5, f64::NAN, f64::INFINITY, 4_294_967_296.0] {
            assert_eq!(saved_queue(bad, 0.0, 0.0, 0.0, 0.0), None, "num {bad}");
            assert_eq!(saved_device(bad, 0.0), None, "status {bad}");
            assert_eq!(saved_device(0.0, bad), None, "isr {bad}");
        }
        assert_eq!(saved_queue(4.0, 0.0, 0.0, 0.0, 65536.0), None);
        assert_eq!(saved_queue(4.0, 2.0_f64.powi(53), 0.0, 0.0, 0.0), None);
        assert_eq!(saved_queue(4.0, 0.0, -1.0, 0.0, 0.0), None);
        assert_eq!(saved_queue(4.0, 0.0, 0.0, 0.5, 0.0), None);
    }
}
