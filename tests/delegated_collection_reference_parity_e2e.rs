//! Bytecode parity against kotlinc for callable references to the members a class has by
//! delegating a collection.
//!
//! PLATFORM-SPECIFIC: a reference reports the JVM signature of the method it names, which the
//! class generates at its own element type. The program itself is the shared one, which runs on
//! every target.

use super::common;

const SOURCE: &str = include_str!("box_regressions/referencesToADelegatedCollectionOfValues.kt");

#[test]
fn references_to_delegated_collection_members_match_kotlinc_bytes() {
    let source = SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline");
    let differences = common::classes_against_kotlinc_module(&[("main.kt", &source)]).differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
