//! kotlinc keeps the value of an early `return@label` of an inlined lambda on the operand stack and
//! allocates no local for it, so the lambda's locals are numbered as if the result were absent: a
//! local declared after an elvis that returns early reuses the elvis temporary's slot.

use super::common;

#[test]
fn a_local_after_an_early_return_in_an_inlined_suspend_lambda_reuses_the_elvis_temporary() {
    const SRC: &str = r#"class Reader {
    suspend fun list(name: String): List<String> = listOf(name)
}

class Lister {
    suspend fun sizes(names: List<String>, aliases: Map<String, String>, reader: Reader): List<Int> =
        names.mapNotNull { name ->
            val alias = aliases[name] ?: return@mapNotNull null
            val found = reader.list(alias)
            found.size
        }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("Lister.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
