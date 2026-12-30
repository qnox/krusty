//! A superclass constructor that takes a value class is reached through its marker accessor, also
//! when the superclass is compiled into a dependency.

use super::common;

const DEPENDENCY: &str = r#"
@JvmInline
value class V(val i: Int)

open class Val(val v: V)

open class Sec {
    var got: V = V(0)

    constructor(v: V) {
        got = v
    }
}
"#;

const SOURCE: &str = r#"
class Header : Val(V(1))

class Secondary : Sec {
    constructor() : super(V(2))
}

class SecondaryToPrimary : Val {
    constructor() : super(V(3))
}

fun box(): String {
    val anonymous = object : Val(V(4)) {}
    val got = "${Header().v.i}${Secondary().got.i}${SecondaryToPrimary().v.i}${anonymous.v.i}"
    return if (got == "1234") "OK" else got
}
"#;

#[test]
fn a_delegation_to_a_dependency_constructor_goes_through_its_marker_accessor() {
    common::Fixture::new()
        .lib("Lib.kt", DEPENDENCY)
        .assert_box_ok(SOURCE);
}
