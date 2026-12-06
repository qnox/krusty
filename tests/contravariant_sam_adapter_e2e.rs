//! A contravariantly projected SAM keeps Kotlin source types in checked IR while the JVM adapter
//! receives the declaration's erased slot.

use super::common;

const JAVA: &str = r#"package neutral;
public interface Sink<T> {
    void accept(T value);
}
"#;

const SOURCE: &str = r#"package sample

import neutral.Sink

fun takeExact(sink: Sink<String?>) {}
fun takeProjected(sink: Sink<in String?>) {}

fun exact(action: (String?) -> Unit) {
    takeExact { action(it) }
}

fun projectedLiteral(action: (String?) -> Unit) {
    takeProjected { action(it) }
}

fun projectedValue(action: (String?) -> Unit) {
    takeProjected(action)
}

fun referenced(value: String?) {}

fun projectedReference() {
    takeProjected(::referenced)
}
"#;

#[test]
fn a_contravariant_sam_adapter_is_byte_identical_to_kotlinc() {
    let java = [("neutral/Sink.java".to_string(), JAVA.to_string())];
    let (library, _) =
        common::javac_compile(&java, &[]).expect("javac builds the repository-owned SAM");

    let classes =
        common::classes_against_kotlinc_module_cp(&[("ProjectedSam.kt", SOURCE)], &[library]);
    assert_eq!(classes.differences(), Vec::<String>::new());
}

// PLATFORM-SPECIFIC: A Java SAM exercises both the reference carrier and the direct JVM adapter.
const BOUND_AND_UNBOUND: &str = r#"package sample

import neutral.Sink

fun deliver(sink: Sink<in String>) {
    sink.accept("K")
}

private var seen = ""

private fun record(value: String) {
    seen += value
}

class Recorder(private val prefix: String) {
    fun record(value: String) {
        seen += prefix + value
    }
}

fun unbound() {
    deliver(::record)
}

fun bound(receiver: Recorder) {
    deliver(receiver::record)
}

fun main() {
    unbound()
    bound(Recorder("O"))
    check(seen == "KOK")
}
"#;

#[test]
fn projected_sam_references_preserve_the_selected_parameter_contract() {
    let java = [("neutral/Sink.java".to_string(), JAVA.to_string())];
    let (library, _) =
        common::javac_compile(&java, &[]).expect("javac builds the repository-owned SAM");
    let classes = common::classes_against_kotlinc_module_cp(
        &[("BoundSam.kt", BOUND_AND_UNBOUND)],
        &[library],
    );
    assert_eq!(classes.differences(), Vec::<String>::new());
}
