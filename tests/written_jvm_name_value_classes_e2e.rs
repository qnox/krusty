//! A function that `@JvmName` renames keeps the written name where its signature mentions a value
//! class, in its declaration, its calls and its references.
//!
//! PLATFORM-SPECIFIC: `@JvmName` is a JVM annotation.

use super::common;

const BASE: &str = r#"
@JvmInline
value class V(val s: String)

class Base {
    @JvmName("result")
    fun wrapped(): V = V("r")

    @JvmName("taken")
    fun take(v: V): String = v.s

    @JvmName("kept")
    internal fun hidden(v: V): V = v

    @JvmName("later")
    suspend fun slow(v: V): V = v

    @JvmName("filled")
    fun pad(v: V = V("f")): String = v.s

    fun here(): String = wrapped().s + take(V("t")) + hidden(V("h")).s + pad()

    fun own(): String = ::wrapped.invoke().s
}

@JvmName("top")
fun outside(v: V): V = v

@JvmName("extended")
fun V.extend(): V = this

@JvmName("defaulted")
fun padded(v: V = V("d")): String = v.s
"#;

const MAIN: &str = r#"
class Holder {
    fun direct(b: Base): String =
        b.wrapped().s + b.take(V("t")) + b.hidden(V("k")).s + b.pad() + b.pad(V("p"))

    fun top(): String = outside(V("o")).s + V("e").extend().s + padded() + padded(V("q"))

    suspend fun waiting(b: Base): String = b.slow(V("s")).s

    fun references(b: Base): String {
        val bound = b::wrapped
        val free = ::outside
        return bound().s + free(V("z")).s
    }
}

fun box(): String {
    val h = Holder()
    val got = Base().here() + Base().own() + h.direct(Base()) + h.top() + h.references(Base())
    return if (got == "rthfrrtkfpoedqrz") "OK" else got
}
"#;

#[test]
fn renamed_functions_over_value_classes_match_kotlinc_bytes() {
    let differences =
        common::classes_against_kotlinc_module(&[("base.kt", BASE), ("main.kt", MAIN)])
            .differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}
