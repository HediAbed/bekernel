use kwemu_state::Access;

use crate::host::{Host, Scalar};
use crate::types::Stat;
use crate::walk::{Mmu, PAGE_BYTES, PAGE_MASK, PAGE_SHIFT, PageFault};

const BYTE: u64 = 1;
const HALF: u64 = 2;
const WORD: u64 = 4;
const BITS_PER_BYTE: u64 = 8;

pub(crate) fn read_width<H: Host>(host: &H, addr: u64, bytes: u64) -> u64 {
    match bytes {
        BYTE => u64::from(host.read::<u8>(addr)),
        HALF => u64::from(host.read::<u16>(addr)),
        WORD => u64::from(host.read::<u32>(addr)),
        _ => host.read::<u64>(addr),
    }
}

pub(crate) fn write_width<H: Host>(host: &mut H, addr: u64, bytes: u64, value: u64) {
    match bytes {
        BYTE => host.write(addr, u8::narrow(value)),
        HALF => host.write(addr, u16::narrow(value)),
        WORD => host.write(addr, u32::narrow(value)),
        _ => host.write(addr, value),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Straddle {
    first: u64,
    second: u64,
    head_bytes: u64,
}

const fn second_page(va: u64) -> u64 {
    (va | PAGE_MASK).wrapping_add(1)
}

const fn fits_in_page(va: u64, bytes: u64) -> bool {
    (va & PAGE_MASK) + bytes <= PAGE_BYTES
}

impl<H: Host> Mmu<'_, H> {
    fn gather(&self, at: Straddle, bytes: u64) -> u64 {
        let mut value = 0;
        let mut index = 0;
        while index < bytes {
            let source = if index < at.head_bytes {
                at.first.wrapping_add(index)
            } else {
                at.second.wrapping_add(index - at.head_bytes)
            };
            value |= u64::from(self.host.read::<u8>(source)) << (index * BITS_PER_BYTE);
            index += 1;
        }
        value
    }

    fn scatter(&mut self, at: Straddle, bytes: u64, value: u64) {
        let mut index = 0;
        while index < bytes {
            let target = if index < at.head_bytes {
                at.first.wrapping_add(index)
            } else {
                at.second.wrapping_add(index - at.head_bytes)
            };
            self.host.write(target, u8::narrow(value >> (index * BITS_PER_BYTE)));
            index += 1;
        }
    }

    #[inline(never)]
    pub fn load_slow(&mut self, va: u64, bytes: u64) -> Result<u64, PageFault> {
        if fits_in_page(va, bytes) {
            let page = self.translate(va, Access::Read)?;
            return Ok(read_width(self.host, page.wrapping_add(va & PAGE_MASK), bytes));
        }
        self.front.stats.bump(Stat::Straddles);
        let next = second_page(va);
        let first = self.read_host(va)?;
        let second = self.read_host(next)?;
        Ok(self.gather(Straddle { first, second, head_bytes: next.wrapping_sub(va) }, bytes))
    }

    pub fn load_bytes(&mut self, va: u64, bytes: u64) -> Result<u64, PageFault> {
        if let Some(host) = self.front.read_hit_bytes(va, bytes) {
            return Ok(read_width(self.host, host, bytes));
        }
        self.load_slow(va, bytes)
    }

    pub fn load<T: Scalar>(&mut self, va: u64) -> Result<T, PageFault> {
        self.load_bytes(va, T::BYTES as u64).map(T::narrow)
    }

    #[inline(never)]
    pub fn store_slow(&mut self, va: u64, bytes: u64, value: u64) -> Result<(), PageFault> {
        if fits_in_page(va, bytes) {
            let host = self.write_host(va, bytes)?;
            write_width(self.host, host, bytes, value);
            return Ok(());
        }
        self.front.stats.bump(Stat::Straddles);
        let next = second_page(va);
        let head_bytes = next.wrapping_sub(va);
        let first = self.write_host(va, head_bytes)?;
        let second = self.write_host(next, bytes - head_bytes)?;
        self.scatter(Straddle { first, second, head_bytes }, bytes, value);
        Ok(())
    }

    pub fn store_bytes(&mut self, va: u64, bytes: u64, value: u64) -> Result<bool, PageFault> {
        if let Some(host) = self.front.write_hit_bytes(va, bytes) {
            write_width(self.host, host, bytes, value);
            return Ok(false);
        }
        self.store_slow(va, bytes, value)?;
        Ok(self.front.smc != 0)
    }

    pub fn store<T: Scalar>(&mut self, va: u64, value: T) -> Result<bool, PageFault> {
        self.store_bytes(va, T::BYTES as u64, value.widen())
    }

    #[inline(never)]
    pub fn store_lanes(&mut self, va: u64, lane_bytes: u64, values: &[u64]) -> Result<bool, PageFault> {
        let count = values.len() as u64;
        self.probe(va, Access::Write)?;
        let last = va.wrapping_add(lane_bytes * count - 1);
        if last >> PAGE_SHIFT != va >> PAGE_SHIFT {
            self.probe(last, Access::Write)?;
        }
        let mut hit_code = false;
        for (lane, value) in values.iter().enumerate() {
            let at = va.wrapping_add(lane as u64 * lane_bytes);
            hit_code = self.store_bytes(at, lane_bytes, *value)? || hit_code;
        }
        Ok(hit_code || self.front.smc != 0)
    }

    pub fn fetch(&mut self, va: u64) -> Result<u32, PageFault> {
        let host = self.exec_host(va)?;
        Ok(self.host.read::<u32>(host))
    }
}
