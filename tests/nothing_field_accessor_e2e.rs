//! `Nothing`-typed field and static property reads realized as accessor calls terminate with
//! `KotlinNothingValueException`, while direct `getstatic`/`getfield` reads and `Nothing?`
//! accessors return without throwing.

use super::common;

const SOURCE: &str = r#"class C {
    companion object {
        val never: Nothing = run { throw IllegalStateException("c") }
    }
}

class Host {
    companion object {
        private val privNever: Nothing = run { throw IllegalStateException("priv") }
        val customNever: Nothing = run { throw IllegalStateException("custom") }
            get() = field
        val nullableNever: Nothing? = null

        fun readPriv(): Nothing = privNever
        fun readPrivStmt() {
            privNever
        }
    }

    fun fromOuter(): Nothing = privNever
}

class HostNullable {
    companion object {
        val nullableNever: Nothing? = null
    }
}

class Outer {
    private val never: Nothing = run { throw IllegalStateException("outer") }
    fun sameClass(): Nothing = never

    inner class Inner {
        fun fromInner(): Nothing = never
        fun fromInnerStmt() {
            never
        }
    }
}

object Obj {
    val objNever: Nothing = run { throw IllegalStateException("obj") }
}

interface Iface {
    companion object {
        val ifaceNever: Nothing = run { throw IllegalStateException("iface") }
    }
}

class WithJvmField {
    @JvmField val never: Nothing = run { throw IllegalStateException("jvmfield") }
}

fun readJvmField(w: WithJvmField): Nothing = w.never

fun box(): String {
    if (HostNullable.nullableNever != null) return "fail nullable"
    return try {
        C.never
    } catch (_: ExceptionInInitializerError) {
        try {
            Host.customNever
        } catch (_: ExceptionInInitializerError) {
            try {
                Obj.objNever
            } catch (_: ExceptionInInitializerError) {
                try {
                    Iface.ifaceNever
                } catch (_: ExceptionInInitializerError) {
                    "OK"
                }
            }
        }
    }
}
"#;

const PRIVATE_TOP_SOURCE: &str = r#"private val topPrivNever: Nothing = run { throw IllegalStateException("top") }

class Reader {
    fun f(): Nothing = topPrivNever
    fun g() {
        topPrivNever
    }
}

fun topSameFacade(): Nothing = topPrivNever
fun topSameFacadeStmt() {
    topPrivNever
}
"#;

#[test]
fn nothing_field_accessor_reads_match_kotlinc() {
    for class in [
        "C",
        "C$Companion",
        "Host",
        "Host$Companion",
        "NothingFieldAccessorKt",
        "Outer",
        "Outer$Inner",
        "Obj",
        "Iface$Companion",
        "WithJvmField",
    ] {
        common::assert_class_matches_kotlinc("NothingFieldAccessor", SOURCE, class);
    }
    for class in ["Reader", "PrivateTopNothingKt"] {
        common::assert_class_matches_kotlinc("PrivateTopNothing", PRIVATE_TOP_SOURCE, class);
    }
    common::expect_box_same_as_kotlinc(SOURCE, "NothingFieldAccessorRun");
}
