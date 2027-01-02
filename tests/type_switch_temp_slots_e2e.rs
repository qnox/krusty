//! kotlinc declares the case index of a `typeSwitch` dispatch as a temporary of the `when`, so its
//! slot stays allocated while the branches run; the slots the branches then take sit above it,
//! even though the store is folded away.

use super::common;

#[test]
fn a_type_switch_keeps_its_case_index_below_a_branchs_inline_result() {
    const SRC: &str = r#"sealed interface Op
object Create : Op
object Delete : Op

inline fun build(f: StringBuilder.() -> Unit): StringBuilder = StringBuilder().apply(f)

class Describer {
    fun describe(op: Op, name: String, extra: List<String>): String {
        check(extra.isEmpty()) { "unexpected $name" }
        return when (op) {
            is Create -> {
                build {
                    append("create ")
                    append(name)
                }.toString()
            }
            is Delete -> "delete"
        }
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("TypeSwitchTemps.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
