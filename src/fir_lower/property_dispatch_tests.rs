//! Which member property accesses dispatch, from the declaration flags the checker records.

use super::properties::member_property_modifiers;
use crate::fir::DeclarationFlags;
use crate::types::Visibility;

fn flags(set: &[u64]) -> DeclarationFlags {
    set.iter().fold(DeclarationFlags::default(), |flags, flag| {
        flags.with(*flag, true)
    })
}

/// Whether a property with `set` flags, declared in an interface or a class (a value class or
/// not) with `visibility`, dispatches.
fn dispatches(set: &[u64], interface: bool, value_class: bool, visibility: Visibility) -> bool {
    member_property_modifiers(flags(set), visibility, interface).dispatches(value_class, visibility)
}

#[test]
fn an_open_or_abstract_class_property_dispatches() {
    assert!(dispatches(
        &[DeclarationFlags::OPEN],
        false,
        false,
        Visibility::Public
    ));
    assert!(dispatches(
        &[DeclarationFlags::ABSTRACT],
        false,
        false,
        Visibility::Public
    ));
}

#[test]
fn an_override_not_marked_final_dispatches_and_a_final_override_does_not() {
    // The parser sets OPEN for an `override` without `final`.
    let open_override = [DeclarationFlags::OVERRIDE, DeclarationFlags::OPEN];
    assert!(dispatches(&open_override, false, false, Visibility::Public));
    let final_override = [DeclarationFlags::OVERRIDE, DeclarationFlags::FINAL_MODIFIER];
    assert!(!dispatches(
        &final_override,
        false,
        false,
        Visibility::Public
    ));
}

#[test]
fn a_final_class_property_does_not_dispatch() {
    assert!(!dispatches(&[], false, false, Visibility::Public));
    assert!(!dispatches(
        &[DeclarationFlags::CUSTOM_GETTER],
        false,
        false,
        Visibility::Public
    ));
}

#[test]
fn an_interface_property_dispatches_unless_it_is_private() {
    assert!(dispatches(&[], true, false, Visibility::Public));
    assert!(dispatches(
        &[DeclarationFlags::CUSTOM_GETTER],
        true,
        false,
        Visibility::Public
    ));
    assert!(!dispatches(
        &[DeclarationFlags::CUSTOM_GETTER],
        true,
        false,
        Visibility::Private
    ));
}

#[test]
fn a_value_class_property_never_dispatches() {
    let open_override = [DeclarationFlags::OVERRIDE, DeclarationFlags::OPEN];
    assert!(!dispatches(&open_override, false, true, Visibility::Public));
    assert!(!dispatches(
        &[DeclarationFlags::ABSTRACT],
        false,
        true,
        Visibility::Public
    ));
}

#[test]
fn a_private_interface_property_has_final_modality() {
    let modifiers = member_property_modifiers(
        flags(&[DeclarationFlags::CUSTOM_GETTER]),
        Visibility::Private,
        true,
    );
    assert_eq!(modifiers.modality, crate::ir::IrPropertyModality::Final);
}
