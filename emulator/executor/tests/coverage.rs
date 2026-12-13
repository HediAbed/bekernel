use kwemu_executor::kinds::{ALL_KINDS, GENERIC_CLASSES, KIND_COUNT};
use kwemu_jit::dispatch::GenericClass;

const fn is_listed(class: GenericClass) -> bool {
    match class {
        GenericClass::Call
        | GenericClass::XzrLoad
        | GenericClass::Fast
        | GenericClass::Atomic
        | GenericClass::Vector => true,
    }
}

#[test]
fn the_kind_list_has_every_kind_once_in_declaration_order() {
    assert_eq!(ALL_KINDS.len(), KIND_COUNT);
    for (index, kind) in ALL_KINDS.iter().enumerate() {
        assert_eq!(*kind as usize, index, "{kind:?} is out of place");
    }
    let last = ALL_KINDS[KIND_COUNT - 1];
    assert_eq!(last as usize + 1, KIND_COUNT, "a kind was added after {last:?}");
}

#[test]
fn the_generic_class_list_has_every_class_once() {
    assert!(GENERIC_CLASSES.iter().all(|class| is_listed(*class)));
    let mut seen = GENERIC_CLASSES.to_vec();
    seen.dedup();
    assert_eq!(seen.len(), GENERIC_CLASSES.len());
}
