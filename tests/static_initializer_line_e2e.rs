//! A static initializer's store opens on its initializer's own line.
//!
//! kotlinc gives a `<clinit>` field store the line of the initializer expression, not of the
//! declaration: `val a: String =\n    make()` stores on the `make()` line. The lines the initializer
//! marks inside itself stay in the table, even an argument on a line of its own that starts at the
//! store's first instruction, where both entries share one offset.

use super::common;

const FACADE: &str = include_str!("box_regressions/aFileFacadeInitializerRuns.kt");

const OBJECT: &str = include_str!("box_regressions/anObjectInitializerRuns.kt");

#[test]
fn a_file_facade_store_opens_on_its_initializer_line() {
    let classes = common::classes_against_kotlinc_module(&[("Facade.kt", FACADE)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

#[test]
fn an_object_store_opens_on_its_initializer_line() {
    let classes = common::classes_against_kotlinc_module(&[("Objects.kt", OBJECT)]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}
