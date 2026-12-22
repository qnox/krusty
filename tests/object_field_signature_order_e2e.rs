//! A named object's backing fields are declared at kotlinc's field-table visit.
//!
//! kotlinc visits the field table after `<clinit>` and the accessors, so a backing field's generic
//! `Signature` interns after the initializer's constants. The fields and the object's `const val`s
//! are declared in source order, and generated static storage, such as a
//! `$cachedSerializer$delegate`, follows them.

use super::common;

const SOURCE: &str = include_str!("box_regressions/anObjectWithAGenericFieldRuns.kt");

#[test]
fn an_object_field_signature_interns_at_the_field_table_visit() {
    let classes = common::classes_against_kotlinc_module(&[("Registry.kt", SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

const INTERLEAVED_SOURCE: &str =
    include_str!("box_regressions/anObjectWithInterleavedConstFieldsRuns.kt");

#[test]
fn an_object_declares_its_const_and_backing_fields_in_source_order() {
    let classes = common::classes_against_kotlinc_module(&[("Limits.kt", INTERLEAVED_SOURCE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}
