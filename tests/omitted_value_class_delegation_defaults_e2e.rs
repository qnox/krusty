//! A superclass call that leaves out a value-class argument of another module's constructor.
//!
//! PLATFORM-SPECIFIC: pins the zero of the value class's carrier that the JVM `$default`
//! constructor takes beside its mask. krusty's klib targets do not yet fill the defaults of a
//! constructor delegation, so the program is not in the shared box regressions.

use super::common;

const LIB: &str = r#"
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

@JvmInline
value class Count(val value: Int)

abstract class Loader(val rule: String = "r", val timeout: Duration = 4.seconds, val count: Count = Count(1))
"#;

const MAIN: &str = r#"
class Loading : Loader()

class Named(rule: String) : Loader(rule)

class Secondary : Loader {
    constructor() : super()
}

fun box(): String {
    val result = listOf(
        Loading().let { "${it.rule}/${it.timeout}/${it.count.value}" },
        "${Named("n").timeout}",
        "${Secondary().timeout}",
        "${object : Loader() {}.timeout}",
    ).joinToString(" ")
    return if (result == "r/4s/1 4s 4s 4s") "OK" else result
}
"#;

#[test]
fn a_superclass_call_omits_a_dependency_constructors_value_class_argument() {
    common::expect_box_ok_against_ref("omitted_value_class_delegation_defaults", LIB, MAIN);
}
