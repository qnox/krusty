//! Differential bytecode checks for object/companion super-constructor self-references and
//! `$$INSTANCE` self-reads inside interface companions.

use super::common;

const SOURCE: &str = include_str!("box_regressions/objectSuperConstructorSelfReference.kt");

#[test]
fn object_super_constructor_self_references_match_kotlinc_bytecode() {
    let report = common::classes_against_kotlinc_module(&[(
        "ObjectSuperConstructorSelfReference.kt",
        SOURCE,
    )]);
    assert_eq!(report.differences(), Vec::<String>::new());
    assert_eq!(
        common::compile_and_run_with_stdlib(SOURCE, "ObjectSuperConstructorSelfReference")
            .as_deref(),
        Some("OK"),
    );
}
