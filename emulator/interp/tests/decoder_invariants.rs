use std::num::NonZeroUsize;
use std::thread;

use kwemu_decode::{Decoded, Kind, decode};
use kwemu_state::abi::SLOT_COUNT;

const PC: u64 = 0x1000_0000;
const WORD_SPACE: u64 = 1 << u32::BITS;
const FALLBACK_THREADS: usize = 4;
const ISA_GATES: [bool; 2] = [false, true];

const fn stores_data_from_a(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Str8I
            | Kind::Str16I
            | Kind::Str32I
            | Kind::Str64I
            | Kind::Str8W
            | Kind::Str16W
            | Kind::Str32W
            | Kind::Str64W
            | Kind::Str8R
            | Kind::Str16R
            | Kind::Str32R
            | Kind::Str64R
            | Kind::Stp32
            | Kind::Stp64
            | Kind::Stp32W
            | Kind::Stp64W
    )
}

const fn stores_data_from_c(kind: Kind) -> bool {
    matches!(kind, Kind::Stp32 | Kind::Stp64 | Kind::Stp32W | Kind::Stp64W)
}

const FIELD_A: u8 = 1;
const FIELD_B: u8 = 2;
const FIELD_C: u8 = 4;
const FIELD_D: u8 = 8;
const FIELD_NAMES: [&str; 4] = ["a", "b", "c", "d"];
const GENERAL_BANK: usize = 64;

const fn general_fields(kind: Kind) -> u8 {
    match kind {
        Kind::Nop
        | Kind::Bcond
        | Kind::BcondX
        | Kind::B
        | Kind::Bl
        | Kind::BF
        | Kind::BlF
        | Kind::Goto
        | Kind::Generic => 0,
        Kind::Movi | Kind::Movk | Kind::Cbz | Kind::CbzX | Kind::Tbz | Kind::TbzX => FIELD_A,
        Kind::Mov
        | Kind::AddI
        | Kind::AddsI
        | Kind::LogicI
        | Kind::AndsI
        | Kind::Rev1
        | Kind::Ubfm
        | Kind::Sbfm
        | Kind::Bfm
        | Kind::Ldr8I
        | Kind::Ldr16I
        | Kind::Ldr32I
        | Kind::Ldr64I
        | Kind::Ldr8W
        | Kind::Ldr16W
        | Kind::Ldr32W
        | Kind::Ldr64W => FIELD_A | FIELD_B,
        Kind::AddsubR
        | Kind::AddsubsR
        | Kind::AddRr
        | Kind::AddsRr
        | Kind::LogicR
        | Kind::AndsR
        | Kind::LogicRor
        | Kind::Csel
        | Kind::Umulh
        | Kind::Smulh
        | Kind::Udiv
        | Kind::Sdiv
        | Kind::Adc
        | Kind::Extr
        | Kind::Lslv
        | Kind::Lsrv
        | Kind::Asrv
        | Kind::Rorv
        | Kind::Ldr8R
        | Kind::Ldr16R
        | Kind::Ldr32R
        | Kind::Ldr64R
        | Kind::Ldp32
        | Kind::Ldp64
        | Kind::Ldp32W
        | Kind::Ldp64W => FIELD_A | FIELD_B | FIELD_C,
        Kind::Madd | Kind::Maddl => FIELD_A | FIELD_B | FIELD_C | FIELD_D,
        Kind::Ccmp
        | Kind::Str8R
        | Kind::Str16R
        | Kind::Str32R
        | Kind::Str64R
        | Kind::LdrV
        | Kind::LdrQR
        | Kind::StrQR => FIELD_B | FIELD_C,
        Kind::Str8I
        | Kind::Str16I
        | Kind::Str32I
        | Kind::Str64I
        | Kind::Str8W
        | Kind::Str16W
        | Kind::Str32W
        | Kind::Str64W
        | Kind::Stp32
        | Kind::Stp64
        | Kind::Stp32W
        | Kind::Stp64W
        | Kind::LdrQI
        | Kind::LdrQW
        | Kind::StrQI
        | Kind::StrQW
        | Kind::LdpQ
        | Kind::LdpQW
        | Kind::StpQ
        | Kind::StpQW
        | Kind::Br
        | Kind::Blr => FIELD_B,
    }
}

const fn leaves_the_block(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::B | Kind::Bl | Kind::Br | Kind::Blr | Kind::Bcond | Kind::Cbz | Kind::Tbz | Kind::Generic
    )
}

fn slot_violation(decoded: Decoded) -> Option<&'static str> {
    let op = decoded.op;
    if stores_data_from_a(op.kind) && usize::from(op.a) >= SLOT_COUNT {
        return Some("store data slot a");
    }
    if stores_data_from_c(op.kind) && usize::from(op.c) >= SLOT_COUNT {
        return Some("store data slot c");
    }
    let fields = [op.a, op.b, op.c, op.d];
    let general = general_fields(op.kind);
    for (index, value) in fields.into_iter().enumerate() {
        if general & (1 << index) != 0 && usize::from(value) >= GENERAL_BANK {
            return Some(FIELD_NAMES[index]);
        }
    }
    if decoded.ends && !leaves_the_block(op.kind) {
        return Some("block end on a kind that continues");
    }
    None
}

fn scan(first: u64, last: u64, isa: bool) -> (u64, Vec<(u32, &'static str)>) {
    let mut found = Vec::new();
    for word in first..last {
        let word = u32::try_from(word).unwrap_or(u32::MAX);
        if let Some(why) = slot_violation(decode(word, PC, isa)) {
            found.push((word, why));
        }
    }
    (last - first, found)
}

#[test]
fn every_one_of_the_2_pow_32_words_decodes_to_slots_inside_the_register_file_and_ends_only_on_leaving_kinds()
{
    let threads = thread::available_parallelism().map_or(FALLBACK_THREADS, NonZeroUsize::get);
    let chunk = WORD_SPACE / threads as u64;
    for isa in ISA_GATES {
        let results: Vec<(u64, Vec<(u32, &str)>)> = thread::scope(|scope| {
            let workers: Vec<_> = (0..threads as u64)
                .map(|index| {
                    let last = if index + 1 == threads as u64 { WORD_SPACE } else { (index + 1) * chunk };
                    scope.spawn(move || scan(index * chunk, last, isa))
                })
                .collect();
            workers.into_iter().map(|worker| worker.join().unwrap_or_default()).collect()
        });
        let visited: u64 = results.iter().map(|(count, _)| count).sum();
        assert_eq!(visited, WORD_SPACE, "isa {isa}: words visited");
        let violations: Vec<&(u32, &str)> = results.iter().flat_map(|(_, found)| found).collect();
        assert!(
            violations.is_empty(),
            "isa {isa}: first violations {:?}",
            &violations[..violations.len().min(8)]
        );
    }
}
