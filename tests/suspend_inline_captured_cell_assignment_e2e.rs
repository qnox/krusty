//! A captured cell assigned from a value that contains a suspension point, in a suspend inline
//! function's marked body, evaluates its holder first. The shared program's declarations are
//! compared byte for byte with kotlinc's; this test runs them from callers whose operations really
//! suspend, and each call must give the result kotlinc's code gives.

use super::common;

const IMPORTS: &str = r#"import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.resume
import kotlin.coroutines.startCoroutine
import kotlin.coroutines.suspendCoroutine
"#;

const CALLERS: &str = r#"var pending: Continuation<Int>? = null
suspend fun later(n: Int): Int = suspendCoroutine { pending = it }

class Three : Src<Long> {
    override suspend fun collect(s: Sink<Long>) {
        s.emit(1L)
        s.emit(2L)
        s.emit(3L)
    }
}

fun run(block: suspend () -> Int): Int {
    var result = -1
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it.getOrThrow() })
    var answer = 10
    while (pending != null) {
        val next = pending!!
        pending = null
        next.resume(answer++)
    }
    return result
}

fun box(): String {
    val folded = run { Three().foldInto(0) { sum, v -> sum + v.toInt() + later(0) }.toInt() }
    if (folded != 39) return "foldInto: $folded"
    val doubled = run { twice(1) { it + later(it) } }
    if (doubled != 22) return "twice: $doubled"
    val added = run { addTwice(5) { it + later(it) } }
    if (added != 15 + 16) return "addTwice: $added"
    val assigned = run { assignTwice(5) { it + later(it) } }
    if (assigned != 31) return "assignTwice: $assigned"
    val plain = run { assignPlain(5) { later(it) } }
    if (plain != 10) return "assignPlain: $plain"
    return "OK"
}
"#;

#[test]
fn a_cell_assigned_from_a_suspension_point_stores_the_resumed_result() {
    let declarations =
        include_str!("box_regressions/suspendInlineAssignsCapturedCellFromSuspensionPoint.kt");
    let source = format!(
        "// WITH_STDLIB\n{IMPORTS}{}",
        declarations.replace("fun box(): String = \"OK\"\n", CALLERS)
    );
    // JVM only: krusty's Native backend does not yet resume a `suspendCoroutine` continuation from
    // outside the coroutine (a null result reaches the unboxing), which kotlinc-native does.
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    assert_eq!(
        common::expect_box_run(
            &source,
            "SuspendInlineAssignsCapturedCellFromSuspensionPoint",
            &[stdlib],
            Some(jdk.as_path())
        ),
        "OK"
    );
}
