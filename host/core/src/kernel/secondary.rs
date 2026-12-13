use std::cell::Cell;

pub const INIT_FLAG_DONE: u32 = 2;
pub const NOT_SUPPORTED: i32 = -38;
pub const SECONDARY_ENTRY: &str = "kw_secondary_entry";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "the data segment flag at {address} is {value}, expected {INIT_FLAG_DONE}: a new instance would initialise the memory again"
)]
pub struct InitFlagNotDone {
    pub address: u64,
    pub value: u32,
}

pub fn check_init_flag(address: u64, value: u32) -> Result<(), InitFlagNotDone> {
    if value == INIT_FLAG_DONE { Ok(()) } else { Err(InitFlagNotDone { address, value }) }
}

#[must_use]
pub fn cpu_text(cpu: u32, text: &str) -> String {
    format!("CPU {cpu}: {text}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum MessageKind {
    Running,
    Err,
    Log,
    Exit,
    Fatal,
    Trap,
}

impl MessageKind {
    const ALL: [Self; 6] = [Self::Running, Self::Err, Self::Log, Self::Exit, Self::Fatal, Self::Trap];

    #[must_use]
    pub fn from_code(code: u32) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.code() == code)
    }

    #[must_use]
    pub const fn code(self) -> u32 {
        self as u32
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    Exit(i32),
    Trap(String),
    Fatal(String),
}

impl Notice {
    #[must_use]
    pub const fn kind(&self) -> MessageKind {
        match self {
            Self::Exit(_) => MessageKind::Exit,
            Self::Trap(_) => MessageKind::Trap,
            Self::Fatal(_) => MessageKind::Fatal,
        }
    }
}

#[derive(Debug)]
pub struct Secondary {
    cpu: u32,
    over: Cell<bool>,
}

impl Secondary {
    #[must_use]
    pub const fn new(cpu: u32) -> Self {
        Self { cpu, over: Cell::new(false) }
    }

    #[must_use]
    pub const fn cpu(&self) -> u32 {
        self.cpu
    }

    #[must_use]
    pub fn is_over(&self) -> bool {
        self.over.get()
    }

    pub fn exit(&self, code: i32) -> Option<Notice> {
        (!self.over.replace(true)).then_some(Notice::Exit(code))
    }

    pub fn trap(&self, text: &str) -> Option<Notice> {
        (!self.over.replace(true)).then(|| Notice::Trap(cpu_text(self.cpu, text)))
    }

    #[must_use]
    pub fn fatal(&self, text: &str) -> Notice {
        Notice::Fatal(cpu_text(self.cpu, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CPU: u32 = 3;
    const FLAG_AT: u64 = 4096;

    #[test]
    fn the_initialised_flag_is_accepted_and_any_other_value_is_named_with_its_address() {
        assert_eq!(check_init_flag(FLAG_AT, INIT_FLAG_DONE), Ok(()));
        let refused = check_init_flag(FLAG_AT, 1).unwrap_err();
        assert_eq!(
            refused.to_string(),
            "the data segment flag at 4096 is 1, expected 2: a new instance would initialise the memory again"
        );
    }

    #[test]
    fn a_message_kind_has_the_code_the_loader_gives_it_and_unknown_codes_are_none() {
        for kind in MessageKind::ALL {
            assert_eq!(MessageKind::from_code(kind.code()), Some(kind));
        }
        let codes: Vec<u32> = MessageKind::ALL.iter().map(|kind| kind.code()).collect();
        assert_eq!(codes, [0, 1, 2, 3, 4, 5]);
        assert_eq!(MessageKind::from_code(6), None);
    }

    #[test]
    fn the_first_exit_or_trap_is_told_to_cpu_zero_and_nothing_after_it() {
        let secondary = Secondary::new(CPU);
        assert_eq!(secondary.exit(7), Some(Notice::Exit(7)));
        assert_eq!(secondary.exit(8), None);
        assert_eq!(secondary.trap("boom"), None);
        assert!(secondary.is_over());
    }

    #[test]
    fn a_trap_names_its_cpu_and_ends_the_cpu_for_every_later_report() {
        let secondary = Secondary::new(CPU);
        assert_eq!(secondary.trap("unreachable"), Some(Notice::Trap("CPU 3: unreachable".to_owned())));
        assert_eq!(secondary.exit(0), None);
        assert_eq!(secondary.trap("again"), None);
    }

    #[test]
    fn a_fatal_report_is_always_told_and_does_not_end_the_cpu() {
        let secondary = Secondary::new(CPU);
        assert_eq!(secondary.fatal("first"), Notice::Fatal("CPU 3: first".to_owned()));
        assert!(!secondary.is_over());
        assert_eq!(secondary.fatal("second"), Notice::Fatal("CPU 3: second".to_owned()));
        assert_eq!(secondary.exit(1), Some(Notice::Exit(1)));
        assert_eq!(secondary.fatal("third"), Notice::Fatal("CPU 3: third".to_owned()));
    }

    #[test]
    fn a_notice_travels_as_the_message_kind_of_its_variant() {
        assert_eq!(Notice::Exit(0).kind(), MessageKind::Exit);
        assert_eq!(Notice::Trap(String::new()).kind(), MessageKind::Trap);
        assert_eq!(Notice::Fatal(String::new()).kind(), MessageKind::Fatal);
    }
}
