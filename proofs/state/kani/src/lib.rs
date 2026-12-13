#![allow(dead_code)]

mod field {
    include!("../../../../emulator/state/src/field.rs");

    #[cfg(kani)]
    mod verify;
}

mod flags {
    include!("../../../../emulator/state/src/flags.rs");
}

mod arith {
    include!("../../../../emulator/state/src/arith.rs");

    #[cfg(kani)]
    mod verify;
}

#[cfg(any(test, kani))]
mod specification {
    include!("../../../../emulator/state/src/specification.rs");
}

mod operand {
    include!("../../../../emulator/state/src/operand.rs");

    #[cfg(kani)]
    mod verify;
}

#[cfg(any(test, kani))]
mod reference;

#[cfg(test)]
mod enumeration;
