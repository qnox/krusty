//! A member call Native expands into its caller still throws on a null receiver, after its
//! arguments have been evaluated.
//!
//! PLATFORM-SPECIFIC: no shared program can hold this. kotlinc's own targets differ on a `null`
//! that an unchecked generic cast gives as a class type: the JVM throws at the call, Wasm fails
//! the cast, and kotlinc-native calls the member. krusty's Native call checks its receiver, and
//! expanding the member must not remove that check.

use super::common::{expect_box_ok_with_stdlib, expect_native_box};

const PROGRAM: &str = r#"
// Expanding a member needs an object to cross the call: this one returns an object of its own.
class Holder {
    var held: Int = 42
}

class Answer {
    fun value(argument: Int): Holder = Holder()
}

@Suppress("UNCHECKED_CAST")
fun <T> unchecked(value: Any?): T = value as T

var log = ""

fun argument(): Int {
    log += "argument"
    return 1
}

fun box(): String = try {
    val missing: Answer = unchecked<Answer>(null)
    "no throw ${missing.value(argument()).held}"
} catch (e: NullPointerException) {
    if (log == "argument") "OK" else "threw before its argument"
}
"#;

#[test]
fn an_expanded_member_call_on_a_null_receiver_throws_on_native() {
    // The JVM/kotlinc run establishes the expected result before Native is held to it.
    expect_box_ok_with_stdlib(PROGRAM, "ExpandedMemberCallOnANullReceiver");
    expect_native_box(PROGRAM, "ExpandedMemberCallOnANullReceiver", "OK");
}
