//! Bytecode parity against kotlinc for constructor default-argument entries over value classes,
//! reached from the declaring file and from another one.
//!
//! PLATFORM-SPECIFIC: which parameters the entry takes boxed is a JVM fact. The one-file program
//! is the shared one, which runs on every target. The superclass calls into another file are here
//! because only the JVM backend realizes one with omitted arguments.

use super::common;

const SHARED: &str = include_str!("box_regressions/valueClassConstructorDefaultStub.kt");

const SUBCLASSES: &str = r#"
class All : O()

class Some : O(N("t"))

class Named : O {
    constructor(z: Int) : super(m = N("x"))
}

class Delegated : O {
    constructor() : super()
}
"#;

#[test]
fn value_class_constructor_default_entries_match_kotlinc_bytes() {
    let source = common::portable_sources::for_jvm(SHARED);
    let (base, main) = source
        .split_once("// FILE: main.kt")
        .expect("the shared program's two files");
    let differences = common::classes_against_kotlinc_module(&[
        ("base.kt", base),
        ("main.kt", main),
        ("subclasses.kt", SUBCLASSES),
    ])
    .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
