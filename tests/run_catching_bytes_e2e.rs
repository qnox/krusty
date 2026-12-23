//! `runCatching` is expanded from its library bytecode like any other inline function, so the
//! bytes match kotlinc's: the `Result.Companion` read it keeps on both paths, the frame `nop`s and
//! the slot its result shares with the lambda's `$i$a` marker.
use super::common;

const SOURCE: &str = r#"
sealed class Outcome {
    class Success : Outcome()
    class Failed(val message: String) : Outcome()
}

fun work(s: String) {
    if (s.isEmpty()) throw IllegalStateException()
}

fun plain(s: String): Result<Unit> = runCatching { work(s) }

fun folded(s: String): Outcome = runCatching { work(s) }.fold(
    onSuccess = { Outcome.Success() },
    onFailure = { e -> Outcome.Failed(e.message ?: e.toString()) },
)

fun stored(s: String): Int {
    val result = runCatching { work(s) }
    println(s)
    return result.hashCode()
}

class Holder {
    fun member(s: String): Result<Unit> {
        val result = runCatching { work(s) }
        return result
    }
}
"#;

#[test]
fn run_catching_matches_kotlinc_bytes() {
    common::assert_class_code_matches_kotlinc("RunCatchingBytes", SOURCE, "RunCatchingBytesKt");
    common::assert_class_code_matches_kotlinc("RunCatchingBytes", SOURCE, "Holder");
}
