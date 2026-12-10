//! After a loop a variable is its entry value or a value one of the loop's writes stored, so it
//! reads as what the entry and every write prove together: `e != null` at the entry and only
//! non-null writes leave `e` non-null. A write that may store `null` leaves it nullable.

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

const SOURCE: &str = include_str!("box_regressions/LoopExitReadsJoinOfLoopWrites.kt");

#[test]
fn a_variable_after_a_loop_keeps_what_its_entry_and_writes_prove() {
    common::expect_box_same_as_kotlinc(SOURCE, "LoopExitJoin");
}

#[test]
fn a_loop_write_that_may_store_null_leaves_the_variable_nullable() {
    const SRC: &str = "fun Any.tag(): String = \"tag\"\n\
fun maybe(): Any? = null\n\
fun cond(): Boolean = true\n\
fun whileLoop(start: Any?): String {\n\
    var e: Any? = start\n\
    if (e == null) return \"\"\n\
    while (cond()) { e = maybe() }\n\
    return e.tag()\n\
}\n\
fun doWhileLoop(start: Any?): String {\n\
    var e: Any? = start\n\
    if (e == null) return \"\"\n\
    do { e = maybe() } while (cond())\n\
    return e.tag()\n\
}\n";
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::front_end_diagnostics(SRC, &[stdlib], Some(jdk.as_path())),
        vec![expected_unsafe_call("Any?"), expected_unsafe_call("Any?")]
    );
}
