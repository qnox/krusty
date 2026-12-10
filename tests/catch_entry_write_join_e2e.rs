//! A catch (or finalizer) can begin at any point of its try body, so a variable the body writes
//! reads there as what the entry and every write prove together: `s = "a"; try { s = "b" } catch
//! ...` leaves `s` a `String`, while one write that may store `null` leaves it `String?`.

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

const SOURCE: &str = include_str!("box_regressions/CatchEntryReadsJoinOfTryWrites.kt");

#[test]
fn a_catch_reads_the_join_of_the_entry_and_the_try_body_writes() {
    common::expect_box_same_as_kotlinc(SOURCE, "CatchEntryJoin");
}

#[test]
fn a_try_body_write_that_may_store_null_leaves_the_variable_nullable() {
    const SRC: &str = "fun after(): Int {\n\
    var s: String? = \"a\"\n\
    try {\n\
        s = null\n\
    } catch (ex: Exception) {\n\
    }\n\
    return s.length\n\
}\n\
fun inCatch(): Int {\n\
    var s: String? = \"a\"\n\
    try {\n\
        s = null\n\
    } catch (ex: Exception) {\n\
        return s.length\n\
    }\n\
    return 0\n\
}\n";
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::front_end_diagnostics(SRC, &[stdlib], Some(jdk.as_path())),
        vec![
            expected_unsafe_call("String?"),
            expected_unsafe_call("String?")
        ]
    );
}
