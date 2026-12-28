//! kotlinc removes the temporary of a safe call over an immutable binding and re-reads the binding
//! for the selector, wherever the selector's inline lambda suspends: the lambda body is its own
//! codegen, so the suspension never sits between the guard's load and the selector's. The call
//! numbers the locals of its `let` body as if the temporary did not exist.

use super::common;

const SUSPENDING_LET_BODY: &str = "\
class Agent {\n\
    suspend fun addKey(key: String): String = key\n\
}\n\
\n\
class Ssh {\n\
    suspend fun writeFile(path: String, content: String) {}\n\
}\n\
\n\
suspend fun deploy(agent: Agent, key: String?, files: Map<String, String>) {\n\
    val context = key?.let { agent.addKey(it) }\n\
    val ssh = Ssh()\n\
    for ((path, content) in files) {\n\
        ssh.writeFile(path, content)\n\
    }\n\
    println(context)\n\
}\n\
";

#[test]
fn a_safe_call_over_a_binding_with_a_suspending_let_body_holds_no_temporary_slot() {
    common::assert_class_code_matches_kotlinc(
        "SafeCallLambdaSuspension",
        SUSPENDING_LET_BODY,
        "SafeCallLambdaSuspensionKt",
    );
}
