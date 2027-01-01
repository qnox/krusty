//! After FixStack saves the operands around an inline body, the slots of the body's locals are laid
//! out in the order kotlinc's inliner meets them once the body's own temporaries are folded, not
//! with the safe-call chain's temporaries numbered ahead of them.

use super::common;

#[test]
fn inline_locals_after_fix_stack_skip_the_folded_chain_temporaries_like_kotlinc() {
    const SRC: &str = r#"import java.io.File
import java.nio.file.Files
import java.nio.file.Path

class Auth(val sock: String?)

class Holder(private val auth: Auth?) {
    val known: String =
        run {
            val parent: Path? = auth?.sock?.let { Path.of(it).parent }
            if (parent != null) {
                Files.createTempFile(parent, "k-", "").toFile().absolutePath
            } else {
                File.createTempFile("k-", "").also { it.deleteOnExit() }.absolutePath
            }
        }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("FixStackInlineSortOrder.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

#[test]
fn a_suspend_body_that_saves_a_stack_inside_its_inline_splice_keeps_kotlincs_slots() {
    const SRC: &str = r#"class Req(val parameters: Map<String, String>?)

sealed class Fv {
    class Str(val v: String) : Fv()
    class Mp(val m: Map<String, Fv>) : Fv()
}

class Svc {
    suspend fun run(id: String, p: Fv.Mp?): String = id + p
}

class Ctl(val svc: Svc) {
    suspend fun exec(id: String, request: Req?): String {
        val parameters =
            request?.parameters?.let { params ->
                Fv.Mp(params.mapValues { (_, v) -> Fv.Str(v) })
            }
        val result = svc.run(id, parameters)
        return result
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("SuspendSavedStackSplice.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
