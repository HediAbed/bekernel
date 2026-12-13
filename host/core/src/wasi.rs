use device_kit::GuestFault;
use device_wasi::{Errno, Platform};

pub const CLOCK_REALTIME: u32 = 0;
pub const CLOCK_THREAD_CPUTIME: u32 = 3;

pub trait ClockStore {
    fn store_clock(&mut self, clock: u32, address: u32) -> Result<(), GuestFault>;
}

#[derive(Debug)]
pub struct PlatformClock<'a, P: Platform>(pub &'a mut P);

impl<P: Platform> ClockStore for PlatformClock<'_, P> {
    fn store_clock(&mut self, clock: u32, address: u32) -> Result<(), GuestFault> {
        let nanoseconds = self.0.clock_ns(clock);
        self.0.write_guest(u64::from(address), &nanoseconds.to_le_bytes())
    }
}

pub fn clock_time_get(store: &mut impl ClockStore, id: u32, time: u32) -> Errno {
    if id > CLOCK_THREAD_CPUTIME {
        return Errno::InvalidArgument;
    }
    match store.store_clock(id, time) {
        Ok(()) => Errno::Success,
        Err(_) => Errno::Fault,
    }
}

#[cfg(test)]
mod tests {
    use device_kit::Host;
    use device_kit::fake::FakeHost;

    use super::*;

    const MEMORY_BYTES: usize = 64;
    const REALTIME_NS: u64 = 1_700_000_000_000_000_000;
    const MONOTONIC_NS: u64 = 123_456_789;
    const TIME_AT: u32 = 8;

    #[derive(Debug)]
    struct Clocks(FakeHost);

    impl Host for Clocks {
        fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), device_kit::GuestFault> {
            self.0.write_guest(address, bytes)
        }

        fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), device_kit::GuestFault> {
            self.0.read_guest(address, target)
        }

        fn raise(&mut self) {}

        fn import_failed(&mut self) -> bool {
            false
        }
    }

    impl Platform for Clocks {
        fn clock_ns(&mut self, clock: u32) -> u64 {
            if clock == CLOCK_REALTIME { REALTIME_NS } else { MONOTONIC_NS }
        }

        fn guest_bytes(&mut self) -> u64 {
            0
        }

        fn console_write(&mut self, _: u32, _: u32) {}

        fn stderr_write(&mut self, _: u32, _: u32) {}

        fn stdin_queued(&mut self) -> u64 {
            0
        }

        fn stdin_read(&mut self, _: u32, _: u32) -> u32 {
            0
        }

        fn file_read(&mut self, _: u32, _: u64, _: u32, _: u32) {}

        fn random_fill(&mut self, _: &mut [u8]) {}
    }

    fn word_at(clocks: &Clocks, address: usize) -> u64 {
        u64::from_le_bytes(clocks.0.memory[address..address + 8].try_into().unwrap())
    }

    #[test]
    fn the_realtime_and_the_monotonic_clocks_are_written_as_little_endian_nanoseconds() {
        let mut clocks = Clocks(FakeHost::with_memory(MEMORY_BYTES));
        assert_eq!(clock_time_get(&mut PlatformClock(&mut clocks), CLOCK_REALTIME, TIME_AT), Errno::Success);
        assert_eq!(word_at(&clocks, TIME_AT as usize), REALTIME_NS);
        assert_eq!(
            clock_time_get(&mut PlatformClock(&mut clocks), CLOCK_THREAD_CPUTIME, TIME_AT),
            Errno::Success
        );
        assert_eq!(word_at(&clocks, TIME_AT as usize), MONOTONIC_NS);
    }

    #[test]
    fn a_clock_above_the_last_known_one_is_invalid_and_a_target_outside_memory_is_a_fault() {
        let mut clocks = Clocks(FakeHost::with_memory(MEMORY_BYTES));
        assert_eq!(
            clock_time_get(&mut PlatformClock(&mut clocks), CLOCK_THREAD_CPUTIME + 1, TIME_AT),
            Errno::InvalidArgument
        );
        assert_eq!(
            clock_time_get(
                &mut PlatformClock(&mut clocks),
                CLOCK_REALTIME,
                u32::try_from(MEMORY_BYTES).unwrap() - 4
            ),
            Errno::Fault
        );
    }
}
