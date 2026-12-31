//! The open-constructor result program of `box_regressions/openConstructorResultInInferredSignature.kt`
//! with the Java collection classes a library constructor comes from: `java.util` exists only on
//! the JVM, so this half of the shape cannot be a shared regression.

use super::common;

#[test]
fn an_open_java_constructor_result_in_an_inferred_signature_matches_kotlinc() {
    let source = r#"
import java.util.ArrayList
import java.util.LinkedHashMap

class S(val id: String)
class L<E>(var held: Any? = null)

fun <T, C : MutableCollection<T>> collect(item: T, into: C): C {
    into.add(item)
    return into
}

fun <T> keep(item: T, into: L<T>): L<T> {
    into.held = item
    return into
}

// A constructor call with nothing to solve its variable is an open result of its enclosing
// call, in a declaration that has no written type as well as in a body.
val collected = collect(S("a"), ArrayList())
val kept = keep(S("b"), L())
fun collectedByFunction() = collect(S("c"), ArrayList())
fun keptByFunction() = keep(S("d"), L())

class Index(servers: List<S>) {
    val byId = servers.associateByTo(LinkedHashMap()) { it.id }
}

fun box(): String {
    val a: ArrayList<S> = collected
    val b: L<S> = kept
    val c: ArrayList<S> = collectedByFunction()
    val d: L<S> = keptByFunction()
    if (a.single().id != "a") return "collected"
    if ((b.held as S).id != "b") return "kept"
    if (c.single().id != "c") return "collectedByFunction"
    if ((d.held as S).id != "d") return "keptByFunction"
    val byId: LinkedHashMap<String, S> = Index(listOf(S("e"))).byId
    if (byId["e"]?.id != "e") return "associateByTo"
    return "OK"
}
"#;
    let classes =
        common::classes_against_kotlinc_module(&[("OpenJavaConstructorResult.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "OpenJavaConstructorResult");
}
