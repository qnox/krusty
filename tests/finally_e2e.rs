//! `try { … } [catch …] finally { … }` — the `finally` runs on the normal path, after a caught
//! exception, and (via a catch-all that re-throws) on an uncaught one. Round-tripped under
//! `-Xverify:all`; the run order is asserted via a log string.

use super::common;

/// A `break` in a `catch` still runs the `finally`, and a `return` there overrides the `break`.
/// The assignment in the catch is visible to that return. Official box `try/finally12.kt`.
#[test]
fn finally_return_overrides_break_in_catch() {
    let src = "fun box(): String {\n\
var x: Any = 42\n\
do {\n\
try {\n\
throw Exception()\n\
} catch (e: Throwable) {\n\
x = \"OK\"\n\
break\n\
x = 117\n\
} finally {\n\
return x.toString()\n\
}\n\
} while (false)\n\
}\n";
    common::expect_box_ok_with_stdlib(src, "F");
}
