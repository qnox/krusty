//! kotlinc's transformed suspend functions carry one line row where the same statement start and
//! chain start land on one instruction: the plain function keeps both, the suspend one repeats
//! neither.

use super::common;

#[test]
fn a_suspend_function_repeats_no_line_row_at_one_instruction() {
    const SRC: &str = r#"class Field(val text: String)

class Gate {
    suspend fun pass(name: String) {}
}

class Reader(private val gate: Gate) {
    suspend fun read(values: Map<String, Field>): String {
        val name = values["name"]?.text ?: error("name required")
        gate.pass(name)
        return name
    }

    suspend fun readWithoutSuspending(values: Map<String, Field>): String {
        val name = values["name"]?.text ?: error("name required")
        return name
    }
}
"#;
    let classes = common::classes_against_kotlinc_module(&[("SuspendDuplicateLineRows.kt", SRC)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
