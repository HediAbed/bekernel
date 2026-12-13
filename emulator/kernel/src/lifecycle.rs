use kwemu_interp::coherence::{EpochCell, MULTI_CPU};
use kwemu_jit::host::Platform;
use kwemu_jit::policy::Jit;
use kwemu_jit::pool::Settings;
use kwemu_mmu::arena::reset_cache;
use kwemu_mmu::counting::count;
use kwemu_mmu::{ClearCause, Cpu, Host};
use kwemu_state::isa::{IMPLEMENTED, Isa};
use kwemu_state::layout::values;
use kwemu_state::{Hart, NO_RESERVATION};

pub const JIT_SETTINGS: Settings = Settings { threshold: 131_072, grow: 32_768 };
const FIRST_GENERATION: u64 = 1;
const NURSERY_OPS: u64 = (values::OP_SLOTS - values::TEN_DEFAULT) as u64;
const RING_MASK: u64 = values::TEN_DEFAULT as u64 - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stop {
    pub tier: u32,
    pub block: u64,
}

fn catch_up_with_epoch<H: Host>(host: &H, epoch: &EpochCell, cpu: &mut Cpu) {
    if !MULTI_CPU {
        return;
    }
    cpu.tail.a64.seen_epoch = host.read_epoch(epoch.address());
    cpu.tail.a64.epoch_pointer = epoch.address();
}

pub fn init_cpu<H: Host, P: Platform>(host: &H, epoch: &EpochCell, jit: &mut Jit<P>, cpu: &mut Cpu) {
    cpu.hart = Hart::new();
    cpu.front.generation = FIRST_GENERATION;
    cpu.front.nursery = NURSERY_OPS;
    cpu.front.ten_mask = RING_MASK;
    cpu.tail.chain.reset();
    cpu.flush_all();
    reset_cache(jit, cpu);
    jit.init(cpu, JIT_SETTINGS);
    cpu.tail.a64.isa = IMPLEMENTED;
    catch_up_with_epoch(host, epoch, cpu);
}

pub fn set_pgd(cpu: &mut Cpu, pgd: u64) {
    cpu.head.pgd = pgd;
    count(&mut cpu.tail.counters.set_pgd_calls, 1);
    cpu.flush_all_because(ClearCause::AddressSpaceSwitch);
    clear_reservation(cpu);
}

pub const fn clear_reservation(cpu: &mut Cpu) {
    cpu.hart.reservation = NO_RESERVATION;
}

pub fn set_isa<P: Platform>(jit: &mut Jit<P>, cpu: &mut Cpu, requested: u64) -> u64 {
    cpu.tail.a64.isa = Isa::enabled_from(requested);
    reset_cache(jit, cpu);
    cpu.tail.a64.isa
}

pub fn host_reset<H: Host, P: Platform>(host: &H, epoch: &EpochCell, jit: &mut Jit<P>, cpu: &mut Cpu) {
    jit.forget_host(cpu, JIT_SETTINGS.threshold);
    reset_cache(jit, cpu);
    catch_up_with_epoch(host, epoch, cpu);
}

#[must_use]
pub const fn last_stop(cpu: &Cpu) -> Stop {
    Stop { tier: cpu.tail.a64.stop_tier, block: cpu.tail.a64.stop_block }
}

#[cfg(test)]
mod tests {
    use kwemu_interp::coherence::EpochCell;
    use kwemu_jit::dispatch::Generics;
    use kwemu_jit::host::Emitted;
    use kwemu_jit::module::{CAP_AVAILABLE, CAP_TABLE};
    use kwemu_mmu::Scalar;
    use kwemu_mmu::abi::boxed_cpu;
    use kwemu_mmu::heat::{EMPTY_PC, NEVER};
    use kwemu_mmu::transfer::empty_pc;
    use kwemu_mmu::types::{POOL_ENTRIES, TRANSFER_WAYS, Transfer};
    use kwemu_state::isa::Feature;

    use super::*;

    const EPOCH_VALUE: u64 = 7;
    const PGD: u64 = 0x8000_1000;
    const RESERVED_ADDRESS: u64 = 0x1234;
    const BLOCK_PC: u64 = 0x40_0000;
    const BLOCK_TAG: u64 = 0x55;
    const STOP_BLOCK: u64 = 0x9000;
    const CACHED_PC: u64 = 0x40_0100;
    const CACHED_INFO: u64 = 77;

    #[derive(Debug)]
    struct EpochHost;

    impl Host for EpochHost {
        fn read<T: Scalar>(&self, _addr: u64) -> T {
            T::narrow(0)
        }

        fn write<T: Scalar>(&mut self, _addr: u64, _value: T) {}

        fn read_irq(&self, _addr: u64) -> u32 {
            0
        }

        fn read_epoch(&self, _addr: u64) -> u64 {
            EPOCH_VALUE
        }
    }

    #[derive(Debug, Default)]
    struct Offering {
        caps: u32,
        asked: u32,
    }

    impl Platform for Offering {
        fn caps(&mut self) -> u32 {
            self.asked += 1;
            self.caps
        }

        fn compile(&mut self, _cpu: &mut Cpu, _length: usize, _slot: u32, _flags: u32) -> bool {
            false
        }

        fn free(&mut self, _slot: u32) {}

        fn table_slot(&self, entry: usize) -> u32 {
            u32::try_from(entry).unwrap_or(0)
        }

        fn generics(&self, _caps: u32) -> Generics {
            Generics { table_ok: false, simd: false, address: 0, isa: Isa(0) }
        }

        fn emit(&mut self, _cpu: &mut Cpu, _members: &[u32], _limit: &mut usize) -> Emitted {
            Emitted::Unsupported
        }

        fn read_irq(&self, _address: u64) -> u32 {
            0
        }
    }

    fn jit_with(caps: u32) -> Jit<Offering> {
        Jit { platform: Offering { caps, asked: 0 } }
    }

    fn started(caps: u32) -> (std::boxed::Box<Cpu>, Jit<Offering>, EpochCell) {
        let mut cpu = boxed_cpu();
        let mut jit = jit_with(caps);
        let epoch = EpochCell::new();
        init_cpu(&EpochHost, &epoch, &mut jit, &mut cpu);
        (cpu, jit, epoch)
    }

    #[test]
    fn a_started_cpu_has_an_empty_cache_a_free_monitor_and_every_feature() {
        let (cpu, _, _) = started(CAP_AVAILABLE | CAP_TABLE);
        assert_eq!(cpu.hart.reservation, NO_RESERVATION);
        assert_eq!(cpu.front.generation, FIRST_GENERATION);
        assert_eq!((cpu.front.nursery, cpu.front.ten_mask), (NURSERY_OPS, RING_MASK));
        assert_eq!((cpu.front.ten_head, cpu.front.ten_tail), (NURSERY_OPS, NURSERY_OPS));
        assert_eq!(cpu.tail.a64.isa, IMPLEMENTED);
        assert!(cpu.table.blocks.iter().all(|block| block.pc == EMPTY_PC));
        assert!(cpu.front.tlb_r.iter().all(|entry| entry.tag == values::INVALID_TAG));
    }

    #[test]
    fn a_started_cpu_asks_the_host_once_and_takes_the_compile_threshold_from_the_settings() {
        let (cpu, jit, _) = started(CAP_AVAILABLE | CAP_TABLE);
        assert_eq!(jit.platform.asked, 1);
        assert_eq!(cpu.tail.jit.caps, CAP_AVAILABLE | CAP_TABLE);
        assert_eq!(cpu.tail.jit.threshold, JIT_SETTINGS.threshold);
        assert_eq!(cpu.tail.jit.grow_threshold, JIT_SETTINGS.grow);
    }

    #[test]
    fn a_host_without_compilation_leaves_every_block_uncompiled() {
        let (cpu, _, _) = started(0);
        assert_eq!(cpu.tail.jit.threshold, NEVER);
    }

    #[test]
    fn the_cross_cpu_epoch_is_followed_only_when_several_cpus_are_built_in() {
        let mut cpu = boxed_cpu();
        let mut jit = jit_with(0);
        let epoch = EpochCell::new();
        init_cpu(&EpochHost, &epoch, &mut jit, &mut cpu);
        let expected = if MULTI_CPU { (EPOCH_VALUE, epoch.address()) } else { (0, 0) };
        assert_eq!((cpu.tail.a64.seen_epoch, cpu.tail.a64.epoch_pointer), expected);
    }

    #[test]
    fn switching_the_address_space_drops_translations_and_the_exclusive_monitor() {
        let (mut cpu, _, _) = started(0);
        cpu.hart.reservation = RESERVED_ADDRESS;
        cpu.front.tlb_r[0].tag = BLOCK_TAG;
        set_pgd(&mut cpu, PGD);
        assert_eq!(cpu.head.pgd, PGD);
        assert_eq!(cpu.hart.reservation, NO_RESERVATION);
        assert_eq!(cpu.front.tlb_r[0].tag, values::INVALID_TAG);
    }

    #[test]
    fn clearing_the_reservation_touches_nothing_else() {
        let (mut cpu, _, _) = started(0);
        cpu.hart.reservation = RESERVED_ADDRESS;
        cpu.front.tlb_r[0].tag = BLOCK_TAG;
        clear_reservation(&mut cpu);
        assert_eq!(cpu.hart.reservation, NO_RESERVATION);
        assert_eq!(cpu.front.tlb_r[0].tag, BLOCK_TAG);
    }

    #[test]
    fn setting_the_isa_keeps_only_implemented_features_and_drops_the_decoded_blocks() {
        let (mut cpu, mut jit, _) = started(0);
        cpu.table.blocks[0].pc = BLOCK_PC;
        let enabled = set_isa(&mut jit, &mut cpu, Feature::Sha512.bit() | Feature::Aes.bit() | !IMPLEMENTED);
        assert_eq!(enabled, Feature::Aes.bit());
        assert_eq!(cpu.tail.a64.isa, Feature::Aes.bit());
        assert_eq!(cpu.table.blocks[0].pc, EMPTY_PC);
    }

    #[test]
    fn a_host_reset_forgets_compiled_code_asks_the_new_host_and_drops_the_blocks() {
        let (mut cpu, mut jit, epoch) = started(0);
        cpu.table.blocks[0].pc = BLOCK_PC;
        cpu.tail.jit.owner[POOL_ENTRIES - 1] = 1;
        jit.platform.caps = CAP_AVAILABLE;
        host_reset(&EpochHost, &epoch, &mut jit, &mut cpu);
        assert_eq!(cpu.tail.jit.caps, CAP_AVAILABLE);
        assert_eq!(cpu.tail.jit.threshold, JIT_SETTINGS.threshold);
        assert_eq!(cpu.tail.jit.owner[POOL_ENTRIES - 1], 0);
        assert_eq!(cpu.table.blocks[0].pc, EMPTY_PC);
    }

    fn remembers(cpu: &Cpu, pc: u64) -> bool {
        cpu.tail.chain.find(pc).is_some()
    }

    #[test]
    fn a_cpu_started_from_zeroed_memory_answers_no_pc_from_its_transfer_cache() {
        let mut cpu = boxed_cpu();
        for ways in &mut cpu.tail.chain.sets {
            *ways = [Transfer::default(); TRANSFER_WAYS];
        }
        init_cpu(&EpochHost, &EpochCell::new(), &mut jit_with(0), &mut cpu);
        for (set, ways) in cpu.tail.chain.sets.iter().enumerate() {
            assert!(ways.iter().all(|way| way.pc == empty_pc(set)), "set {set}");
        }
        assert!(!remembers(&cpu, 0));
    }

    #[test]
    fn switching_the_address_space_is_counted_with_its_own_cause() {
        let (mut cpu, _, _) = started(0);
        cpu.tail.chain.insert(CACHED_PC, CACHED_INFO);
        set_pgd(&mut cpu, PGD);
        set_pgd(&mut cpu, PGD);
        assert_eq!(cpu.tail.counters.set_pgd_calls, 2);
        assert_eq!(cpu.tail.chain.clears[ClearCause::AddressSpaceSwitch as usize], 1);
        assert_eq!(cpu.tail.chain.clears[ClearCause::FlushAll as usize], 0);
    }

    #[test]
    fn switching_the_address_space_forgets_the_transfers() {
        let (mut cpu, _, _) = started(0);
        cpu.tail.chain.insert(CACHED_PC, CACHED_INFO);
        set_pgd(&mut cpu, PGD);
        assert!(!remembers(&cpu, CACHED_PC));
    }

    #[test]
    fn a_host_reset_and_a_new_isa_forget_the_transfers() {
        let (mut cpu, mut jit, epoch) = started(0);
        cpu.tail.chain.insert(CACHED_PC, CACHED_INFO);
        host_reset(&EpochHost, &epoch, &mut jit, &mut cpu);
        assert!(!remembers(&cpu, CACHED_PC));
        cpu.tail.chain.insert(CACHED_PC, CACHED_INFO);
        set_isa(&mut jit, &mut cpu, Feature::Aes.bit());
        assert!(!remembers(&cpu, CACHED_PC));
    }

    #[test]
    fn the_last_stop_is_what_the_run_loop_recorded() {
        let (mut cpu, _, _) = started(0);
        cpu.tail.a64.stop_tier = 4;
        cpu.tail.a64.stop_block = STOP_BLOCK;
        assert_eq!(last_stop(&cpu), Stop { tier: 4, block: STOP_BLOCK });
    }
}
