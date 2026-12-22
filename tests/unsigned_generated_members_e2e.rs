//! Members kotlinc generates over an unsigned property or constructor parameter.
//!
//! An unsigned type is an inline class over its signed carrier, so kotlinc treats it the way it
//! treats any value class:
//!
//! - a value class over `UInt` compares through `UInt.equals-impl0` and renders through
//!   `UInt.toString-impl`, appending the text as an object;
//! - a data class hashes a `UInt?` property by unboxing it after the null test, then calling
//!   `UInt.hashCode-impl`, and its `@Metadata` records a component's descriptor exactly when a
//!   reader cannot rebuild it (`component1(): UInt` is `()I`, `component2(): UInt?` is not);
//! - a value class over another value class compares through that class's `equals-impl0`;
//! - a class whose constructor takes a non-null or nullable unsigned parameter declares that
//!   constructor private and adds a public one with a trailing `DefaultConstructorMarker`, which
//!   every call site uses;
//! - a value class over `ULong?` passes the box to its static members, and its `constructor-impl`,
//!   like any nullable carrier's, takes a `@Nullable` value and returns a `@NotNull` one.
//!
//! These used to differ from kotlinc, and a value class over `UInt` failed verification at run
//! time.
use super::common;

const SRC: &str = include_str!("box_regressions/unsignedGeneratedMembersRun.kt");

fn assert_byte_identical(class: &str) {
    match common::byte_diff_against_kotlinc_cp(
        "UnsignedMembers",
        &common::portable_sources::for_jvm(SRC),
        class,
        &[common::stdlib_jar()],
    ) {
        None => panic!("{class}: reference toolchain unavailable"),
        Some(Ok(())) => {}
        Some(Err(e)) => panic!("{e}"),
    }
}

#[test]
fn a_value_class_over_an_unsigned_type_matches_kotlinc() {
    assert_byte_identical("t/V");
}

#[test]
fn a_value_class_over_a_value_class_matches_kotlinc() {
    assert_byte_identical("t/Tag");
}

#[test]
fn a_data_class_over_unsigned_properties_matches_kotlinc() {
    assert_byte_identical("t/D");
}

#[test]
fn an_unsigned_constructor_parameter_hides_the_constructor() {
    assert_byte_identical("t/P");
    assert_byte_identical("t/Q");
    assert_byte_identical("t/S");
}

#[test]
fn an_unsigned_template_and_constructor_calls_match_kotlinc() {
    assert_byte_identical("t/UnsignedMembersKt");
}

/// The `ULong?` carrier is a reference: no member unboxes it before passing it on.
#[test]
fn a_value_class_over_a_nullable_unsigned_type_matches_kotlinc() {
    assert_byte_identical("t/W");
}

#[test]
fn a_value_class_over_a_nullable_reference_matches_kotlinc() {
    assert_byte_identical("t/Text");
}
