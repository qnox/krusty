//! `runCatching` around a suspension point is expanded from library bytecode too, and keeps the
//! state machine's slots where kotlinc has them.
use super::common;

const SOURCE: &str = r#"
sealed class Outcome {
    class Success : Outcome()
    class Failed(val message: String) : Outcome()
}

suspend fun work(s: String) {
    if (s.isEmpty()) throw IllegalStateException()
}

class Runner {
    suspend fun run(s: String): Outcome = runCatching { work(s) }.fold(
        onSuccess = { Outcome.Success() },
        onFailure = { e -> Outcome.Failed(e.message ?: e.toString()) },
    )
}
"#;

#[test]
fn suspending_run_catching_matches_kotlinc_bytes() {
    common::assert_class_code_matches_kotlinc("RunCatchingSuspendBytes", SOURCE, "Runner");
}
